#!/usr/bin/env python3
"""Single source of truth for the pinned Blood compiler toolchain.

Commands:
  show [field]       Print the pin (or one field: version, sha256-amd64, sha256-arm64, commit, image).
  check              Fail-closed drift check for every consumer of tools/blood/toolchain.env.
  upgrade <version>  Bump the pin, workspace.blood and live prose allowlist to a newer Blood release.
  sync-licenses      Mirror package.lock Blood dependencies into package-licenses.json.

Standard library only; Python 3.10+.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import urllib.error
import urllib.request
from collections.abc import Iterator
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
PIN_REL = Path("tools/blood/toolchain.env")
WORKSPACE_REL = Path("workspace.blood")
PACKAGE_LOCK_REL = Path("package.lock")
LICENSES_REL = Path("package-licenses.json")
PACKAGE_JSON_REL = Path("package.json")
NODE_TOOLCHAIN_REL = Path("tools/node-toolchain.env")
BLOOD_REPO_NORMALIZED = "https://github.com/anomalyco/blood"
BLOOD_RELEASES_URL = "https://github.com/anomalyco/blood/releases/download"
BLOOD_API_COMMITS_URL = "https://api.github.com/repos/anomalyco/blood/commits"

PIN_KEYS = (
    "BLOOD_VERSION",
    "BLOOD_SHA256_AMD64",
    "BLOOD_SHA256_ARM64",
    "BLOOD_COMMIT",
)

NODE_PIN_KEYS = (
    "NODE_VERSION",
    "NODE_SHA256_AMD64",
    "NODE_SHA256_ARM64",
    "PNPM_VERSION",
    "PNPM_SHA256",
)

SHOW_FIELDS = {
    "version": "BLOOD_VERSION",
    "sha256-amd64": "BLOOD_SHA256_AMD64",
    "sha256-arm64": "BLOOD_SHA256_ARM64",
    "commit": "BLOOD_COMMIT",
}

SEMVER_RE = re.compile(
    r"^(?P<major>0|[1-9]\d*)\.(?P<minor>0|[1-9]\d*)\.(?P<patch>0|[1-9]\d*)"
    r"(?:-(?P<prerelease>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+(?P<build>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$"
)
SHA256_RE = re.compile(r"^[0-9a-fA-F]{64}$")
COMMIT_RE = re.compile(r"^[0-9a-fA-F]{40}$")
TOOLCHAIN_RE = re.compile(r'(?m)^(\s*toolchain:\s*")[^"]*(".*)$')
TOOLCHAIN_VALUE_RE = re.compile(r'(?m)^\s*toolchain:\s*"([^"]*)"')
PIN_LINE_RE = re.compile(r"^([A-Z0-9_]+)=(.*)$")

LITERAL_TAG_FILES = (
    "justfile",
    "scripts/dev.sh",
    ".github/actions/blood-image/action.yml",
)
DOCKERFILES = ("Dockerfile", "tools/blood/Dockerfile")

DENY_FILES = {
    "apps/policy/graph_tests.blood",
    "apps/policy/policy_tests.blood",
    "bench/tests/report_tests.blood",
    "packages/runtime/replay/dedup_key.blood",
    "tools/test-blood-pin.py",
    "tools/test-fuzz-check.py",
    "tools/test-test-harness.py",
}

PROSE_FILES = (
    "README.md",
    "AGENTS.md",
    "CONTRIBUTING.md",
    "bench/README.md",
    "tools/blood/README.md",
    "frontend/src/protocol/README.md",
)
# Files with measured-version prose: never auto-rewrite, report them as leftovers for manual review.
REVIEW_MANUALLY_FILES = (
    "docs/architecture/performance-budget.md",
)
WEBSITE_SOURCE_SUFFIXES = (".astro", ".ts", ".tsx")
GITHUB_SOURCE_SUFFIXES = (".yml", ".yaml", ".md")
LITERAL_TAG_RE = re.compile(r"zerodeck-blood-dev:\d+\.\d+")
PIN_SOURCE_RE = re.compile(r"(?<!\S)\.\s+(?:/tmp/blood-toolchain\.env|toolchain\.env)(?=\s|;|$)")
PNPM_ARG_RE = re.compile(r"(?m)^\s*ARG\s+PNPM_VERSION=(\S+)\s*$")
PNPM_SHA_ARG_RE = re.compile(r"(?m)^\s*ARG\s+PNPM_SHA256=(\S+)\s*$")
PNPM_DEV_RE = re.compile(r'(?m)^\s*PNPM_VERSION="([^"]*)"\s*$')

SKIP_DIRS = {
    ".git",
    ".blood",
    ".dev-home",
    ".dev-homebrew",
    "node_modules",
    "dist",
    ".astro",
    ".venv",
    "__pycache__",
    "notes",
}


class PinError(Exception):
    """User-facing failure printed as `error: ...` with exit status 1."""


def resolve_repo_root(value: str | None) -> Path:
    if value is None:
        return ROOT
    return Path(value).resolve()


def read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def dev_shell_sources(repo_root: Path) -> list[Path]:
    paths = [repo_root / "scripts/dev.sh"]
    lib_dir = repo_root / "scripts" / "lib"
    if lib_dir.is_dir():
        paths.extend(sorted(path for path in lib_dir.glob("*.sh") if path.is_file()))
    return paths


def read_dev_shell(repo_root: Path) -> str:
    return "\n".join(read_text(path) for path in dev_shell_sources(repo_root) if path.is_file())


def parse_semver(value: str) -> tuple[int, int, int, int, tuple[tuple[int, int | str], ...]] | None:
    match = SEMVER_RE.fullmatch(value)
    if match is None:
        return None
    prerelease = match.group("prerelease")
    if prerelease is not None:
        for identifier in prerelease.split("."):
            if identifier.isdigit() and len(identifier) > 1 and identifier.startswith("0"):
                return None
        pre_key: tuple[tuple[int, int | str], ...] = tuple(
            (0, int(identifier)) if identifier.isdigit() else (1, identifier)
            for identifier in prerelease.split(".")
        )
        pre_flag = 0
    else:
        pre_key = ()
        pre_flag = 1
    return (
        int(match.group("major")),
        int(match.group("minor")),
        int(match.group("patch")),
        pre_flag,
        pre_key,
    )


def parse_pin_text(text: str) -> tuple[dict[str, str], list[str]]:
    values: dict[str, str] = {}
    errors: list[str] = []
    for lineno, raw in enumerate(text.splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if "=" not in line:
            errors.append(f"{PIN_REL}:{lineno}: expected KEY=VALUE")
            continue
        key, value = line.split("=", 1)
        key = key.strip()
        value = value.strip()
        if key not in PIN_KEYS:
            errors.append(f"{PIN_REL}:{lineno}: unknown pin key {key!r}")
            continue
        if key in values:
            errors.append(f"{PIN_REL}:{lineno}: duplicate pin key {key}")
            continue
        values[key] = value
    for key in PIN_KEYS:
        if key not in values:
            errors.append(f"{PIN_REL}: missing pin key {key}")
    return values, errors


def parse_node_toolchain_text(text: str) -> tuple[dict[str, str], list[str]]:
    values: dict[str, str] = {}
    errors: list[str] = []
    for lineno, raw in enumerate(text.splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if "=" not in line:
            errors.append(f"{NODE_TOOLCHAIN_REL}:{lineno}: expected KEY=VALUE")
            continue
        key, value = line.split("=", 1)
        key = key.strip()
        value = value.strip()
        if key not in NODE_PIN_KEYS:
            errors.append(f"{NODE_TOOLCHAIN_REL}:{lineno}: unknown pin key {key!r}")
            continue
        if key in values:
            errors.append(f"{NODE_TOOLCHAIN_REL}:{lineno}: duplicate pin key {key}")
            continue
        values[key] = value
    for key in NODE_PIN_KEYS:
        if key not in values:
            errors.append(f"{NODE_TOOLCHAIN_REL}: missing pin key {key}")
    for key in ("NODE_SHA256_AMD64", "NODE_SHA256_ARM64", "PNPM_SHA256"):
        value = values.get(key)
        if value is not None and SHA256_RE.fullmatch(value) is None:
            errors.append(f"pin {key} must be 64 hex characters: {value!r}")
    for key in ("NODE_VERSION", "PNPM_VERSION"):
        value = values.get(key)
        if value is not None and parse_semver(value) is None:
            errors.append(f"pin {key} is not valid SemVer: {value!r}")
    return values, errors


def validate_pin_values(values: dict[str, str]) -> list[str]:
    errors: list[str] = []
    version = values.get("BLOOD_VERSION")
    if version is not None and parse_semver(version) is None:
        errors.append(f"pin BLOOD_VERSION is not valid SemVer: {version!r}")
    for key in ("BLOOD_SHA256_AMD64", "BLOOD_SHA256_ARM64"):
        value = values.get(key)
        if value is not None and SHA256_RE.fullmatch(value) is None:
            errors.append(f"pin {key} must be 64 hex characters: {value!r}")
    commit = values.get("BLOOD_COMMIT")
    if commit is not None and COMMIT_RE.fullmatch(commit) is None:
        errors.append(f"pin BLOOD_COMMIT must be 40 hex characters: {commit!r}")
    return errors


def load_pin(repo_root: Path) -> dict[str, str]:
    pin_path = repo_root / PIN_REL
    if not pin_path.is_file():
        raise PinError(f"missing pin file {PIN_REL}")
    values, errors = parse_pin_text(read_text(pin_path))
    errors.extend(validate_pin_values(values))
    if errors:
        raise PinError("; ".join(errors))
    return values


def pin_image(pin: dict[str, str]) -> str:
    return f"zerodeck-blood-dev:{pin['BLOOD_VERSION']}"


def is_denied(rel: str) -> bool:
    return rel in DENY_FILES or rel.startswith("notes/")


def non_comment_lines(text: str) -> Iterator[str]:
    for raw in text.splitlines():
        line = raw.strip()
        if line and not line.startswith("#"):
            yield line


def has_non_comment_reference(text: str, needle: str) -> bool:
    return any(needle in line for line in non_comment_lines(text))


def has_copy_line(text: str, source: str) -> bool:
    for line in non_comment_lines(text):
        tokens = line.split()
        if not tokens or tokens[0].upper() != "COPY":
            continue
        args = [token for token in tokens[1:] if not token.startswith("--")]
        if len(args) >= 2 and args[-2] == source:
            return True
    return False


def sources_pin_file(text: str) -> bool:
    return any(PIN_SOURCE_RE.search(line) for line in non_comment_lines(text))


def normalize_repo_url(url: str) -> str:
    normalized = url.strip().rstrip("/")
    if normalized.endswith(".git"):
        normalized = normalized[: -len(".git")]
    return normalized


def is_blood_repo_url(url: str) -> bool:
    return normalize_repo_url(url).lower() == BLOOD_REPO_NORMALIZED


def run_check(repo_root: Path) -> int:
    errors: list[str] = []
    pin_path = repo_root / PIN_REL
    pin: dict[str, str] = {}
    if not pin_path.is_file():
        errors.append(f"missing pin file {PIN_REL}")
    else:
        pin, parse_errors = parse_pin_text(read_text(pin_path))
        errors.extend(parse_errors)
        errors.extend(validate_pin_values(pin))

    workspace_path = repo_root / WORKSPACE_REL
    ws_version: str | None = None
    if not workspace_path.is_file():
        errors.append(f"missing {WORKSPACE_REL}")
    else:
        workspace = read_text(workspace_path)
        ws_match = TOOLCHAIN_VALUE_RE.search(workspace)
        if ws_match is None:
            errors.append(f"{WORKSPACE_REL} is missing a toolchain declaration")
        else:
            ws_version = ws_match.group(1)
    if pin.get("BLOOD_VERSION") and ws_version is not None:
        if ws_version != pin["BLOOD_VERSION"]:
            errors.append(
                f"{WORKSPACE_REL} toolchain {ws_version!r} does not match pin "
                f"BLOOD_VERSION {pin['BLOOD_VERSION']!r}"
            )

    for rel in DOCKERFILES:
        path = repo_root / rel
        if not path.is_file():
            errors.append(f"missing {rel}")
            continue
        text = read_text(path)
        for match in re.finditer(
            r"(?m)^\s*ARG\s+(BLOOD_VERSION|BLOOD_SHA256_AMD64|BLOOD_SHA256_ARM64)\b",
            text,
        ):
            errors.append(
                f"{rel} declares ARG {match.group(1)}; it must COPY and source "
                "tools/blood/toolchain.env instead"
            )
        expected_pin = "tools/blood/toolchain.env" if rel == "Dockerfile" else "toolchain.env"
        if not has_copy_line(text, expected_pin):
            errors.append(f"{rel} must COPY {expected_pin} into the image")
        if not sources_pin_file(text):
            errors.append(
                f"{rel} must source the copied pin file "
                "(. /tmp/blood-toolchain.env or . toolchain.env)"
            )

    justfile_path = repo_root / "justfile"
    if justfile_path.is_file() and not has_non_comment_reference(
        read_text(justfile_path), "tools/blood/toolchain.env"
    ):
        errors.append("justfile must reference tools/blood/toolchain.env")

    for rel in LITERAL_TAG_FILES:
        path = repo_root / rel
        if not path.is_file():
            errors.append(f"missing {rel}")
            continue
        text = read_text(path)
        tag_match = LITERAL_TAG_RE.search(text)
        if tag_match is not None:
            errors.append(
                f"{rel} contains a hardcoded {tag_match.group(0)} image tag; "
                "derive it from tools/blood/toolchain.env"
            )

    for path in dev_shell_sources(repo_root):
        if not path.is_file():
            continue
        rel = path.relative_to(repo_root).as_posix()
        tag_match = LITERAL_TAG_RE.search(read_text(path))
        if tag_match is not None:
            errors.append(
                f"{rel} contains a hardcoded {tag_match.group(0)} image tag; "
                "derive it from tools/blood/toolchain.env"
            )

    dev_script = repo_root / "scripts/dev.sh"
    if dev_script.is_file():
        text = read_dev_shell(repo_root)
        if "tools/blood/toolchain.env" not in text:
            errors.append("scripts/dev.sh must read BLOOD_VERSION from tools/blood/toolchain.env")
        if "BLOOD_VERSION" not in text:
            errors.append("scripts/dev.sh does not reference BLOOD_VERSION from the pin")
    else:
        errors.append("missing scripts/dev.sh")

    # pnpm version single source of truth: package.json packageManager, mirrored by Dockerfile
    # ARG PNPM_VERSION and scripts/dev.sh so neither can drift silently.
    pnpm_version: str | None = None
    package_json_path = repo_root / PACKAGE_JSON_REL
    if not package_json_path.is_file():
        errors.append(f"missing {PACKAGE_JSON_REL}")
    else:
        try:
            package_json = json.loads(read_text(package_json_path))
        except json.JSONDecodeError as exc:
            errors.append(f"{PACKAGE_JSON_REL} is not valid JSON: {exc}")
        else:
            package_manager = package_json.get("packageManager") if isinstance(package_json, dict) else None
            match = re.fullmatch(r"pnpm@(.+)", package_manager) if isinstance(package_manager, str) else None
            if match is None:
                errors.append(f"{PACKAGE_JSON_REL} must declare packageManager pnpm@<version>")
            else:
                pnpm_version = match.group(1)
    if pnpm_version is not None:
        dockerfile_path = repo_root / "Dockerfile"
        if dockerfile_path.is_file():
            docker_pnpm = PNPM_ARG_RE.findall(read_text(dockerfile_path))
            if not docker_pnpm:
                errors.append("Dockerfile must declare ARG PNPM_VERSION=<version> matching package.json")
            for value in docker_pnpm:
                if value != pnpm_version:
                    errors.append(
                        f"Dockerfile PNPM_VERSION {value!r} does not match package.json pnpm@{pnpm_version}"
                    )
        if dev_script.is_file():
            dev_text = read_dev_shell(repo_root)
            dev_pnpm = [value for value in PNPM_DEV_RE.findall(dev_text) if value]
            if dev_pnpm:
                for value in dev_pnpm:
                    if value != pnpm_version:
                        errors.append(
                            f"scripts/dev.sh PNPM_VERSION {value!r} does not match package.json pnpm@{pnpm_version}"
                        )
            elif not all(token in dev_text for token in ("package.json", "packageManager", "PNPM_VERSION=")):
                errors.append(
                    'scripts/dev.sh must declare PNPM_VERSION="<version>" or read packageManager '
                    'pnpm@<version> from package.json'
                )
            if "PNPM_SHA256" not in dev_text:
                errors.append(
                    "scripts/dev.sh must verify the pnpm tarball against PNPM_SHA256 from "
                    "tools/node-toolchain.env"
                )
            if "pnpm-${PNPM_VERSION}.tgz" not in dev_text and "pnpm-${pnpm_version}.tgz" not in dev_text:
                errors.append(
                    "scripts/dev.sh must download the pinned pnpm-<version>.tgz tarball"
                )

    # Node.js + pnpm tarball pin: tools/node-toolchain.env must carry every digest fail-closed
    # and its pnpm version must match package.json.
    node_pin: dict[str, str] = {}
    node_env_path = repo_root / NODE_TOOLCHAIN_REL
    if not node_env_path.is_file():
        errors.append(f"missing pin file {NODE_TOOLCHAIN_REL}")
    else:
        node_pin, node_errors = parse_node_toolchain_text(read_text(node_env_path))
        errors.extend(node_errors)
        if pnpm_version is not None and node_pin.get("PNPM_VERSION") not in (None, pnpm_version):
            errors.append(
                f"{NODE_TOOLCHAIN_REL} PNPM_VERSION {node_pin['PNPM_VERSION']!r} does not match "
                f"package.json pnpm@{pnpm_version}"
            )

    dockerfile_path = repo_root / "Dockerfile"
    if dockerfile_path.is_file():
        docker_text = read_text(dockerfile_path)
        pnpm_shas = PNPM_SHA_ARG_RE.findall(docker_text)
        if not pnpm_shas:
            errors.append(
                f"Dockerfile must declare ARG PNPM_SHA256=<digest> matching {NODE_TOOLCHAIN_REL}"
            )
        expected_pnpm_sha = node_pin.get("PNPM_SHA256")
        if expected_pnpm_sha is not None:
            for value in pnpm_shas:
                if value != expected_pnpm_sha:
                    errors.append(
                        f"Dockerfile PNPM_SHA256 {value!r} does not match "
                        f"{NODE_TOOLCHAIN_REL} {expected_pnpm_sha!r}"
                    )
        active = "\n".join(non_comment_lines(docker_text))
        if "pnpm-${PNPM_VERSION}.tgz" not in active:
            errors.append("Dockerfile must download the pinned pnpm-${PNPM_VERSION}.tgz tarball")
        if "sha256sum -c" not in active or "${PNPM_SHA256}" not in active:
            errors.append(
                "Dockerfile must verify the pnpm tarball against PNPM_SHA256 from "
                f"{NODE_TOOLCHAIN_REL}"
            )
        if "pnpm@" in active:
            errors.append(
                "Dockerfile must install pnpm from the verified tarball, not pnpm@<version>"
            )

    action = repo_root / ".github/actions/blood-image/action.yml"
    if action.is_file():
        text = read_text(action)
        if "tools/blood/toolchain.env" not in text:
            errors.append(".github/actions/blood-image/action.yml must read tools/blood/toolchain.env")
        if not re.search(r"(?m)^\s*id:\s*pin\s*$", text):
            errors.append(".github/actions/blood-image/action.yml is missing its `pin` step id")
        if "steps.pin.outputs.version" not in text:
            errors.append(
                ".github/actions/blood-image/action.yml must tag the image with "
                "steps.pin.outputs.version"
            )
    else:
        errors.append("missing .github/actions/blood-image/action.yml")

    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1
    print(f"blood-pin: ok (Blood {pin['BLOOD_VERSION']})")
    return 0


def run_show(repo_root: Path, field: str | None) -> int:
    pin = load_pin(repo_root)
    if field is None:
        print(f"version={pin['BLOOD_VERSION']}")
        print(f"sha256-amd64={pin['BLOOD_SHA256_AMD64']}")
        print(f"sha256-arm64={pin['BLOOD_SHA256_ARM64']}")
        print(f"commit={pin['BLOOD_COMMIT']}")
        print(f"image={pin_image(pin)}")
        return 0
    if field == "image":
        print(pin_image(pin))
        return 0
    print(pin[SHOW_FIELDS[field]])
    return 0


def fetch_text(url: str, timeout: int = 20) -> str:
    request = urllib.request.Request(
        url,
        headers={
            "User-Agent": "zerodeck-blood-pin",
            "Accept": "application/vnd.github+json, text/plain;q=0.9, */*;q=0.8",
        },
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        data = response.read()
    return data.decode("utf-8")


def parse_sums_file(text: str, version: str) -> dict[str, str]:
    entries: dict[str, str] = {}
    for lineno, raw in enumerate(text.splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        match = re.match(r"^([0-9a-fA-F]{64})\s+\*?(.+)$", line)
        if match is None:
            raise PinError(f"SHA256SUMS line {lineno} is not '<sha256>  <file>': {raw!r}")
        digest = match.group(1).lower()
        name = Path(match.group(2).strip()).name
        if name in entries and entries[name] != digest:
            raise PinError(f"SHA256SUMS has conflicting digests for {name}")
        entries[name] = digest

    def pick(tokens: tuple[str, ...]) -> str | None:
        for token in tokens:
            for name in (
                f"blood-{version}-linux-{token}.tar.gz",
                f"blood-{version}-{token}.tar.gz",
            ):
                if name in entries:
                    return entries[name]
        for name, digest in entries.items():
            if name.startswith(f"blood-{version}-") and any(token in name for token in tokens):
                return digest
        return None

    found: dict[str, str] = {}
    amd64 = pick(("x86_64", "amd64"))
    arm64 = pick(("aarch64", "arm64"))
    if amd64 is not None:
        found["amd64"] = amd64
    if arm64 is not None:
        found["arm64"] = arm64
    return found


def fetch_sums(version: str) -> dict[str, str]:
    url = f"{BLOOD_RELEASES_URL}/v{version}/SHA256SUMS.txt"
    try:
        text = fetch_text(url)
    except Exception as exc:  # urllib raises several exception types (HTTPError/URLError/timeout)
        raise PinError(
            f"failed to fetch {url}: {exc}; pass --sums-file PATH to upgrade offline"
        ) from exc
    return parse_sums_file(text, version)


def fetch_release_commit(version: str) -> str | None:
    url = f"{BLOOD_API_COMMITS_URL}/v{version}"
    try:
        payload = json.loads(fetch_text(url))
    except Exception:
        return None
    commit = payload.get("sha") if isinstance(payload, dict) else None
    if isinstance(commit, str) and COMMIT_RE.fullmatch(commit):
        return commit.lower()
    return None


def rewrite_pin_text(text: str, updates: dict[str, str]) -> str:
    lines = text.splitlines(keepends=True)
    seen: set[str] = set()
    output: list[str] = []
    for line in lines:
        body = line.rstrip("\r\n")
        ending = line[len(body) :]
        match = PIN_LINE_RE.match(body)
        if match is not None and match.group(1) in updates:
            key = match.group(1)
            body = f"{key}={updates[key]}"
            seen.add(key)
        output.append(body + ending)
    missing = sorted(set(updates) - seen)
    if missing:
        raise PinError(f"cannot rewrite missing pin keys: {', '.join(missing)}")
    return "".join(output)


def rewrite_workspace_toolchain(text: str, version: str) -> str:
    updated, count = TOOLCHAIN_RE.subn(
        lambda match: f"{match.group(1)}{version}{match.group(2)}",
        text,
        count=1,
    )
    if count != 1:
        raise PinError(f"{WORKSPACE_REL} is missing a toolchain declaration")
    return updated


def version_regex(version: str) -> re.Pattern[str]:
    return re.compile(
        r"(?<![\d.])" + re.escape(version) + r"(?!\d)(?!\.\d)"
    )


def rewrite_prose_text(
    text: str,
    pattern: re.Pattern[str],
    replacement: str,
    sha_updates: list[tuple[str, str]],
    comments_only: bool = False,
) -> tuple[str, int]:
    output: list[str] = []
    total = 0
    for line in text.splitlines(keepends=True):
        if comments_only and not line.lstrip().startswith("#"):
            output.append(line)
            continue
        new_line, count = pattern.subn(replacement, line)
        for old_sha, new_sha in sha_updates:
            occurrences = new_line.count(old_sha)
            if occurrences:
                new_line = new_line.replace(old_sha, new_sha)
                count += occurrences
        output.append(new_line)
        total += count
    return "".join(output), total


def collect_allowlist(repo_root: Path) -> list[str]:
    paths: set[str] = set()
    for rel in PROSE_FILES:
        if (repo_root / rel).is_file():
            paths.add(rel)
    docs = repo_root / "docs"
    if docs.is_dir():
        for path in docs.rglob("*.md"):
            if path.is_file():
                paths.add(path.relative_to(repo_root).as_posix())
    website_src = repo_root / "website/src"
    if website_src.is_dir():
        for path in website_src.rglob("*"):
            if path.is_file() and path.suffix in WEBSITE_SOURCE_SUFFIXES:
                paths.add(path.relative_to(repo_root).as_posix())
    github = repo_root / ".github"
    if github.is_dir():
        for path in github.rglob("*"):
            if path.is_file() and path.suffix in GITHUB_SOURCE_SUFFIXES:
                paths.add(path.relative_to(repo_root).as_posix())
    if (repo_root / "Dockerfile").is_file():
        paths.add("Dockerfile")
    return sorted(
        path
        for path in paths
        if not is_denied(path) and path not in REVIEW_MANUALLY_FILES
    )


def scan_leftovers(
    repo_root: Path,
    pattern: re.Pattern[str],
    simulated: dict[str, str],
) -> list[tuple[str, int]]:
    leftovers: list[tuple[str, int]] = []
    for current, dirs, files in os.walk(repo_root):
        dirs[:] = sorted(name for name in dirs if name not in SKIP_DIRS)
        current_path = Path(current)
        for name in sorted(files):
            path = current_path / name
            try:
                rel = path.relative_to(repo_root).as_posix()
            except ValueError:
                continue
            if is_denied(rel):
                continue
            try:
                data = path.read_bytes()
            except OSError:
                continue
            if b"\x00" in data[:4096]:
                continue
            try:
                text = data.decode("utf-8")
            except UnicodeDecodeError:
                continue
            if rel in simulated:
                text = simulated[rel]
            count = len(pattern.findall(text))
            if count:
                leftovers.append((rel, count))
    return sorted(leftovers)


def run_upgrade(args: argparse.Namespace) -> int:
    repo_root = resolve_repo_root(args.repo_root)
    old_pin = load_pin(repo_root)
    old_version = old_pin["BLOOD_VERSION"]
    new_version = args.version
    old_semver = parse_semver(old_version)
    new_semver = parse_semver(new_version)
    if new_semver is None:
        raise PinError(f"invalid SemVer version: {new_version!r}")
    if old_semver is None:
        raise PinError(f"current pinned version is not valid SemVer: {old_version!r}")
    if not new_semver > old_semver:
        raise PinError(f"new version {new_version} must be greater than pinned {old_version}")

    amd64 = args.sha256_amd64.lower() if args.sha256_amd64 else None
    arm64 = args.sha256_arm64.lower() if args.sha256_arm64 else None
    if amd64 is not None and SHA256_RE.fullmatch(amd64) is None:
        raise PinError(f"--sha256-amd64 must be 64 hex characters: {args.sha256_amd64!r}")
    if arm64 is not None and SHA256_RE.fullmatch(arm64) is None:
        raise PinError(f"--sha256-arm64 must be 64 hex characters: {args.sha256_arm64!r}")

    offline = args.sums_file is not None or (
        args.sha256_amd64 is not None and args.sha256_arm64 is not None
    )
    if args.sums_file is not None:
        sums_path = Path(args.sums_file)
        if not sums_path.is_file():
            raise PinError(f"--sums-file not found: {sums_path}")
        try:
            sums_text = read_text(sums_path)
        except OSError as exc:
            raise PinError(f"cannot read --sums-file {sums_path}: {exc}") from exc
        sums = parse_sums_file(sums_text, new_version)
        if amd64 is None:
            amd64 = sums.get("amd64")
        if arm64 is None:
            arm64 = sums.get("arm64")
    elif amd64 is None or arm64 is None:
        sums = fetch_sums(new_version)
        if amd64 is None:
            amd64 = sums.get("amd64")
        if arm64 is None:
            arm64 = sums.get("arm64")
    if amd64 is None or arm64 is None:
        missing = []
        if amd64 is None:
            missing.append("x86_64")
        if arm64 is None:
            missing.append("aarch64")
        raise PinError(
            f"SHA256SUMS has no digest for Blood {new_version} linux {'/'.join(missing)} tarball"
        )
    if SHA256_RE.fullmatch(amd64) is None or SHA256_RE.fullmatch(arm64) is None:
        raise PinError("resolved Blood SHA-256 digests are not 64 hex characters")

    commit = args.commit.lower() if args.commit else None
    if commit is not None:
        if COMMIT_RE.fullmatch(commit) is None:
            raise PinError(f"--commit must be 40 hex characters: {args.commit!r}")
    else:
        commit = old_pin["BLOOD_COMMIT"]
        if not offline:
            fetched = fetch_release_commit(new_version)
            if fetched is not None:
                commit = fetched
            else:
                print(
                    f"note: could not resolve the Blood commit for v{new_version}; "
                    f"keeping BLOOD_COMMIT {old_pin['BLOOD_COMMIT']}",
                    file=sys.stderr,
                )
        else:
            print(
                f"note: offline upgrade; keeping BLOOD_COMMIT {old_pin['BLOOD_COMMIT']} "
                "(pass --commit to update)",
                file=sys.stderr,
            )

    updates = {
        "BLOOD_VERSION": new_version,
        "BLOOD_SHA256_AMD64": amd64,
        "BLOOD_SHA256_ARM64": arm64,
        "BLOOD_COMMIT": commit,
    }
    pin_path = repo_root / PIN_REL
    workspace_path = repo_root / WORKSPACE_REL
    if not workspace_path.is_file():
        raise PinError(f"missing {WORKSPACE_REL}")
    old_pin_text = read_text(pin_path)
    old_workspace_text = read_text(workspace_path)
    new_pin_text = rewrite_pin_text(old_pin_text, updates)
    new_workspace_text = rewrite_workspace_toolchain(old_workspace_text, new_version)

    pattern = version_regex(old_version)
    sha_updates: list[tuple[str, str]] = []
    if old_pin["BLOOD_SHA256_AMD64"] != amd64:
        sha_updates.append((old_pin["BLOOD_SHA256_AMD64"], amd64))
    if old_pin["BLOOD_SHA256_ARM64"] != arm64:
        sha_updates.append((old_pin["BLOOD_SHA256_ARM64"], arm64))
    planned: dict[str, str] = {
        str(PIN_REL): new_pin_text,
        str(WORKSPACE_REL): new_workspace_text,
    }
    replacement_counts: dict[str, int] = {}
    for rel in collect_allowlist(repo_root):
        path = repo_root / rel
        try:
            old_text = read_text(path)
        except (OSError, UnicodeDecodeError):
            continue
        new_text, count = rewrite_prose_text(
            old_text,
            pattern,
            new_version,
            sha_updates,
            comments_only=rel == "Dockerfile",
        )
        if count:
            planned[rel] = new_text
            replacement_counts[rel] = count

    simulated = dict(planned)
    leftovers = scan_leftovers(repo_root, pattern, simulated)

    print(f"Blood toolchain upgrade {old_version} -> {new_version}")
    if args.dry_run:
        print("plan (dry-run, no files changed):")
    else:
        print("updated:")
    print(f"  {PIN_REL} (4 values)")
    print(f"  {WORKSPACE_REL} (1 value)")
    for rel in sorted(replacement_counts):
        count = replacement_counts[rel]
        noun = "replacement" if count == 1 else "replacements"
        print(f"  {rel} ({count} {noun})")
    if leftovers:
        print("review these leftovers (outside the allowlist; update or regenerate):")
        for rel, count in leftovers:
            noun = "occurrence" if count == 1 else "occurrences"
            print(f"  {rel}: {count} {noun}")
    else:
        print("review these leftovers: none")

    if args.dry_run:
        print("dry-run: no files changed")
        return 0

    for rel, text in planned.items():
        (repo_root / rel).write_text(text, encoding="utf-8")

    print("next steps:")
    print("  1. Rebuild the images:")
    print("       just setup")
    print(
        "       docker build --build-arg DEV_UID=\"$(id -u)\" --build-arg DEV_GID=\"$(id -g)\" "
        f"-t zerodeck-blood-dev:{new_version} -f tools/blood/Dockerfile tools/blood"
    )
    print(
        "       docker build --build-arg DEV_UID=\"$(id -u)\" --build-arg DEV_GID=\"$(id -g)\" "
        "--target dev -t zerodeck-dev:local ."
    )
    print(
        "  2. In `workspace.blood`, add `source: .Blood` (or `.Git { url, path? }`) to every root "
        "`Grant` before running package commands (required since 0.0.27; rejected by 0.0.26)."
    )
    print(
        "  3. In the new image, run `blood pkg update`, then `blood pkg fetch`, then dry-run and "
        "apply `blood rewrite --to <version> --from <old> --apply --allow-dirty`; review notes "
        "against `blood check` (most rewrite notes are advisory false positives)."
    )
    print(
        "  4. Review the `package.lock` diff, then run "
        "`python3 tools/blood-pin.py sync-licenses --force-hashes`."
    )
    print(
        "  5. Migrate release-mandated capabilities and policy: for 0.0.27+ `tls.Tls`, add "
        "`Dep { name: \"tls\", source: .Blood, caps: [.Fs] }`, thread `needs { tls.Tls }`, provide "
        "`tls.Disabled` at roots/tests, remove the old `http->tls` Grant, and update the policy "
        "exception plus `Grant.source`/`Dep.source` validation."
    )
    print(
        "  6. Run the gates: `just check-blood`, `just check-policy`, `just lint-infra`, and "
        "`just docs-links`."
    )
    print(
        "  7. Re-measure versioned docs and smoke fixtures, then regenerate the badge: "
        "`node website/scripts/generate-badge.mjs`."
    )
    return 0


def parse_package_lock(text: str) -> list[dict[str, str]]:
    deps: list[dict[str, str]] = []
    for match in re.finditer(r"LockedDep\s*\{(.*?)\}", text, re.S):
        body = match.group(1)
        dep: dict[str, str] = {}
        for field in ("name", "url", "commit", "hash"):
            field_match = re.search(
                rf'(?m)^\s*{field}:\s*"([^"]*)"',
                body,
            )
            if field_match is None:
                raise PinError(f"{PACKAGE_LOCK_REL} entry is missing {field}")
            dep[field] = field_match.group(1)
        deps.append(dep)
    return deps


def run_sync_licenses(args: argparse.Namespace) -> int:
    repo_root = resolve_repo_root(args.repo_root)
    lock_path = repo_root / PACKAGE_LOCK_REL
    licenses_path = repo_root / LICENSES_REL
    if not lock_path.is_file():
        raise PinError(f"missing {PACKAGE_LOCK_REL}")
    if not licenses_path.is_file():
        raise PinError(f"missing {LICENSES_REL}")
    deps = parse_package_lock(read_text(lock_path))
    blood_deps = [dep for dep in deps if is_blood_repo_url(dep["url"])]
    if not blood_deps:
        print("package-licenses.json: no Blood dependencies in package.lock")
        return 0
    try:
        licenses: dict[str, Any] = json.loads(read_text(licenses_path))
    except json.JSONDecodeError as exc:
        raise PinError(f"{LICENSES_REL} is not valid JSON: {exc}") from exc
    packages = licenses.get("packages")
    license_source = licenses.get("license_source")
    if not isinstance(packages, dict):
        raise PinError(f"{LICENSES_REL} is missing a packages object")
    if not isinstance(license_source, str):
        raise PinError(f"{LICENSES_REL} is missing a license_source string")

    commits: set[str] = set()
    mismatches: list[tuple[str, str, str]] = []
    commit_updates = 0
    hash_updates = 0
    for dep in blood_deps:
        name = dep["name"]
        entry = packages.get(name)
        if not isinstance(entry, dict):
            raise PinError(f"{LICENSES_REL} has no packages.{name} entry")
        commit = dep["commit"].lower()
        if COMMIT_RE.fullmatch(commit) is None:
            raise PinError(f"package.lock {name} commit is not 40 hex characters: {commit!r}")
        commits.add(commit)
        if entry.get("commit") != commit:
            entry["commit"] = commit
            commit_updates += 1
        lock_hash = dep["hash"]
        recorded_hash = entry.get("hash")
        if lock_hash.startswith("blake3:") and lock_hash != recorded_hash:
            mismatches.append((name, str(recorded_hash), lock_hash))
            if args.force_hashes:
                entry["hash"] = lock_hash
                hash_updates += 1

    if len(commits) != 1:
        raise PinError(
            "Blood dependencies in package.lock have differing commits: "
            + ", ".join(sorted(commits))
        )
    new_commit = next(iter(commits))

    if mismatches and not args.force_hashes:
        for name, old_hash, new_hash in mismatches:
            print(
                f"error: {name}: blake3 hash differs: package.lock has {new_hash}, "
                f"{LICENSES_REL} has {old_hash} (pass --force-hashes to update)",
                file=sys.stderr,
            )
        return 1

    updated_source, source_count = re.subn(
        r"(at commit\s+)[0-9a-fA-F]{40}",
        lambda match: f"{match.group(1)}{new_commit}",
        license_source,
    )
    if source_count == 0:
        raise PinError(
            f"{LICENSES_REL} license_source does not contain an 'at commit <sha>' reference"
        )
    licenses["license_source"] = updated_source
    new_json = json.dumps(licenses, indent=2, ensure_ascii=False) + "\n"
    old_json = read_text(licenses_path)
    if new_json != old_json:
        licenses_path.write_text(new_json, encoding="utf-8")
        print(
            f"updated {LICENSES_REL}: {commit_updates} commit(s), {hash_updates} hash(es) "
            f"-> {new_commit}"
        )
    else:
        print(f"{LICENSES_REL} up to date ({new_commit})")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="blood-pin.py",
        description="Manage the pinned Blood compiler toolchain (tools/blood/toolchain.env).",
    )
    subparsers = parser.add_subparsers(dest="command", required=True)

    show_parser = subparsers.add_parser("show", help="print a pin field or all fields")
    show_parser.add_argument(
        "field",
        nargs="?",
        choices=[*SHOW_FIELDS, "image"],
        help="field to print (default: all fields as key=value lines)",
    )
    show_parser.add_argument("--repo-root", help="repository root (default: script parent)")

    check_parser = subparsers.add_parser("check", help="verify every pin consumer matches the pin")
    check_parser.add_argument("--repo-root", help="repository root (default: script parent)")

    upgrade_parser = subparsers.add_parser("upgrade", help="bump the pinned Blood toolchain")
    upgrade_parser.add_argument("version", help="new Blood version (strict SemVer, greater than pin)")
    upgrade_parser.add_argument("--sha256-amd64", help="x86_64 tarball SHA-256 (64 hex)")
    upgrade_parser.add_argument("--sha256-arm64", help="aarch64 tarball SHA-256 (64 hex)")
    upgrade_parser.add_argument("--commit", help="Blood git commit (40 hex)")
    upgrade_parser.add_argument("--sums-file", help="offline SHA256SUMS.txt from the Blood release")
    upgrade_parser.add_argument("--dry-run", action="store_true", help="print the plan, change nothing")
    upgrade_parser.add_argument("--repo-root", help="repository root (default: script parent)")

    sync_parser = subparsers.add_parser(
        "sync-licenses",
        help="mirror package.lock Blood dependency commits/hashes into package-licenses.json",
    )
    sync_parser.add_argument(
        "--force-hashes",
        action="store_true",
        help="write changed blake3 hashes instead of failing closed",
    )
    sync_parser.add_argument("--repo-root", help="repository root (default: script parent)")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        if args.command == "show":
            return run_show(resolve_repo_root(args.repo_root), args.field)
        if args.command == "check":
            return run_check(resolve_repo_root(args.repo_root))
        if args.command == "upgrade":
            return run_upgrade(args)
        if args.command == "sync-licenses":
            return run_sync_licenses(args)
    except PinError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    parser.error(f"unknown command: {args.command}")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
