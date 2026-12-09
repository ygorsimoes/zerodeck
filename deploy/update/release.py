#!/usr/bin/env python3
"""Plan, cut and verify ZeroDeck releases without a release pull request.

The release source of truth is the git tag plus the GitHub Release. release commits are
buildable commits reachable only from their tag; nothing is pushed to a branch or to `main`. A
version can be reserved (a tag without a published release) and must never be reused.

Subcommands:
  plan       derive the version floor, bump, notes/changelog ranges and candidate state
  cut        create the release commit/tag/draft and dispatch the pipeline
  candidate  select the single active draft candidate
  body       render/refresh the release body with the attached asset digests
  assets     read dist/SHA256SUMS.txt into a JSON asset table
  verify     check the requested operation's postconditions
"""

from __future__ import annotations

import argparse
import base64
import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SEMVER_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
STABLE_TAG_RE = re.compile(r"^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
BETA_TAG_RE = re.compile(
    r"^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-beta\.([1-9][0-9]*)$"
)
RELEASE_HEADING_RE = re.compile(r"^## \[([0-9]+\.[0-9]+\.[0-9]+)\]")
CARGO_VERSION_RE = re.compile(r'^version = "([^"]+)" # x-zerodeck-version$', re.MULTILINE)
MARKERS = [
    "Cargo.toml",
    "Cargo.lock",
    "fuzz/Cargo.lock",
    "Dockerfile",
    "frontend/package.json",
    "hosts/python/pyproject.toml",
]


class ReleaseError(RuntimeError):
    """A release invariant was violated."""


def die(message: str) -> int:
    print(f"release: {message}", file=sys.stderr)
    return 1


def run(cmd: list[str], cwd: Path | None = None, input_text: str | None = None) -> str:
    proc = subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        input=input_text,
        text=True,
        capture_output=True,
    )
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        display: list[str] = []
        redact_next = False
        for argument in cmd:
            if redact_next:
                display.append("<redacted>")
                redact_next = False
                continue
            if argument in ("--github-token",):
                display.append(argument)
                redact_next = True
                continue
            if "AUTHORIZATION" in argument.upper() or "BEARER " in argument.upper():
                display.append("<redacted>")
                continue
            display.append(argument)
        raise ReleaseError(f"{' '.join(display)} failed: {detail}")
    return proc.stdout


def git(root: Path, *args: str) -> str:
    return run(["git", "-C", str(root), *args])


def git_show(root: Path, ref: str, path: str) -> str:
    return git(root, "show", f"{ref}:{path}")


def rev_parse(root: Path, ref: str) -> str:
    return git(root, "rev-parse", "--verify", f"{ref}^{{commit}}").strip()


def tag_exists(root: Path, tag: str) -> bool:
    proc = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}"],
        capture_output=True,
        text=True,
    )
    return proc.returncode == 0


def git_tags(root: Path) -> list[str]:
    return [line.strip() for line in git(root, "tag", "--list").splitlines() if line.strip()]


def parse_stable(value: str) -> tuple[int, int, int] | None:
    match = SEMVER_RE.fullmatch(value)
    if not match:
        return None
    return tuple(int(part) for part in match.groups())  # type: ignore[return-value]


def parse_tag(tag: str) -> tuple[str, tuple[int, int, int], int | None] | None:
    stable = STABLE_TAG_RE.fullmatch(tag)
    if stable:
        return ("stable", tuple(int(part) for part in stable.groups()), None)  # type: ignore
    beta = BETA_TAG_RE.fullmatch(tag)
    if beta:
        major, minor, patch, number = beta.groups()
        return ("beta", (int(major), int(minor), int(patch)), int(number))
    return None


def version_text(parts: tuple[int, int, int]) -> str:
    return ".".join(str(part) for part in parts)


def cargo_version(root: Path, ref: str) -> str:
    try:
        text = git_show(root, ref, "Cargo.toml")
    except ReleaseError as error:
        raise ReleaseError(f"cannot read Cargo.toml at {ref}: {error}") from error
    match = CARGO_VERSION_RE.search(text)
    if not match:
        raise ReleaseError(f"{ref}:Cargo.toml has no x-zerodeck-version marker")
    return match.group(1)


def changelog_top(root: Path, ref: str) -> str | None:
    try:
        text = git_show(root, ref, "CHANGELOG.md")
    except ReleaseError:
        return None
    for line in text.splitlines():
        match = RELEASE_HEADING_RE.match(line)
        if match:
            return match.group(1)
    return None


def gh_json(gh: str, repo: str, endpoint: str) -> object:
    return json.loads(run([gh, "api", f"repos/{repo}/{endpoint}"]))


def gh_optional_json(gh: str, repo: str, endpoint: str) -> object | None:
    proc = subprocess.run(
        [gh, "api", f"repos/{repo}/{endpoint}"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        return None
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None


def releases(gh: str, repo: str) -> list[dict]:
    payload = gh_json(gh, repo, "releases?per_page=100")
    if not isinstance(payload, list):
        raise ReleaseError("unexpected releases response")
    return payload


def release_tag(release: dict) -> str:
    return str(release.get("tag_name") or "")


def release_version(release: dict) -> tuple[int, int, int] | None:
    parsed = parse_tag(release_tag(release))
    return parsed[1] if parsed else None


def release_key(release: dict) -> tuple:
    parsed = parse_tag(release_tag(release))
    if not parsed:
        return ()
    kind, parts, number = parsed
    if kind == "stable":
        return (*parts, 1, ())
    identifiers = []
    for part in str(number).split("."):
        identifiers.append((0, int(part)) if part.isdigit() else (1, part))
    return (*parts, 0, tuple(identifiers))


def latest_release(
    items: list[dict], *, stable: bool
) -> dict | None:
    best: tuple[tuple, dict] | None = None
    for item in items:
        if item.get("draft"):
            continue
        if stable and item.get("prerelease"):
            continue
        key = release_key(item)
        if not key:
            continue
        if best is None or key > best[0]:
            best = (key, item)
    return best[1] if best else None


def load_migration(root: Path) -> dict:
    path = root / "deploy/update/release-migration.json"
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as error:
        raise ReleaseError(
            f"missing {path}; the migration baseline is required while main declares a version "
            "that no tag has reserved"
        ) from error
    version = document.get("version")
    sha = document.get("sha")
    if not isinstance(version, str) or not SEMVER_RE.fullmatch(version):
        raise ReleaseError(f"{path} has an invalid version")
    if not isinstance(sha, str) or not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ReleaseError(f"{path} has an invalid sha")
    return document


def is_ancestor(root: Path, ancestor: str, descendant: str) -> bool:
    proc = subprocess.run(
        ["git", "-C", str(root), "merge-base", "--is-ancestor", ancestor, descendant],
        capture_output=True,
        text=True,
    )
    return proc.returncode == 0


def reachable_baseline(root: Path, ref: str, source: str) -> str:
    """Return a commit that is an ancestor of source and represents the floor.

    A release commit created by this train lives only on its tag. Its parent is the
    main commit it was cut from, so the baseline for the next bump is that parent;
    an older release commit that is on main is itself a valid baseline.
    """
    commit = rev_parse(root, ref)
    if is_ancestor(root, commit, source):
        return commit
    parent = git(root, "rev-parse", f"{commit}^").strip()
    if not is_ancestor(root, parent, source):
        raise ReleaseError(f"baseline {ref} is not reachable from main")
    return parent


def validate_migration(root: Path, document: dict, declared: str, source: str) -> None:
    sha = document["sha"]
    if document["version"] != declared:
        raise ReleaseError(
            f"migration baseline declares {document['version']}, but main declares {declared}"
        )
    try:
        rev_parse(root, sha)
    except ReleaseError as error:
        raise ReleaseError(f"migration baseline commit is missing: {sha}") from error
    proc = subprocess.run(
        ["git", "-C", str(root), "merge-base", "--is-ancestor", sha, source],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise ReleaseError(f"migration baseline {sha} is not an ancestor of {source}")
    if cargo_version(root, sha) != declared:
        raise ReleaseError(f"migration baseline {sha} does not declare {declared}")
    top = changelog_top(root, sha)
    if top != declared:
        raise ReleaseError(
            f"migration baseline {sha} has CHANGELOG top {top!r}, expected {declared!r}"
        )


def channel_tag(gh: str, repo: str, channel: str) -> str | None:
    name = "testing" if channel == "beta" else "stable"
    payload = gh_optional_json(gh, repo, f"contents/{name}.json?ref=channels")
    if not isinstance(payload, dict):
        return None
    content = payload.get("content")
    if not isinstance(content, str) or not content:
        return None
    try:
        document = json.loads(base64.b64decode(content))
    except (ValueError, json.JSONDecodeError):
        return None
    if not isinstance(document, dict):
        return None
    # A signed channel document has no `tag` field: `target` is `<tag>/<asset>` and `version` is
    # the same tag without the `v` prefix. Prefer the exact download target, then the version, and
    # keep the legacy `tag` field as a fallback for older documents.
    target = document.get("target")
    if isinstance(target, str):
        candidate = target.split("/", 1)[0]
        if parse_tag(candidate):
            return candidate
    version = document.get("version")
    if isinstance(version, str):
        candidate = f"v{version.removeprefix('v')}"
        if parse_tag(candidate):
            return candidate
    tag = document.get("tag")
    return tag if isinstance(tag, str) else None


def semver_from_cliff(value: str) -> str:
    value = value.strip()
    if value.startswith("zerodeck-baseline/"):
        value = value.split("/", 1)[1]
    value = value.removeprefix("v")
    if not SEMVER_RE.fullmatch(value):
        raise ReleaseError(f"git-cliff returned an unusable version: {value!r}")
    return value


def bumped_version(
    root: Path,
    source: str,
    base_sha: str,
    base_version: str,
    *,
    cliff: str,
) -> str:
    tmp = Path(tempfile.mkdtemp(prefix="zerodeck-bump-"))
    try:
        clone = tmp / "clone"
        run(
            [
                "git",
                "clone",
                "--quiet",
                "--no-tags",
                "--no-hardlinks",
                str(root),
                str(clone),
            ]
        )
        run(["git", "-C", str(clone), "checkout", "--quiet", source])
        run(
            [
                "git",
                "-C",
                str(clone),
                "tag",
                f"zerodeck-baseline/v{base_version}",
                base_sha,
            ]
        )
        pattern = r"^(?:zerodeck-baseline/)?v[0-9]+\.[0-9]+\.[0-9]+$"
        out = run(
            [
                cliff,
                "--config",
                str(root / "cliff.toml"),
                "--workdir",
                str(clone),
                "--bumped-version",
                "--tag-pattern",
                pattern,
            ]
        )
        return semver_from_cliff(out)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def draft_source(gh: str, repo: str, draft: dict, root: Path) -> str | None:
    tag = release_tag(draft)
    refs = [tag] if tag else []
    target = draft.get("target_commitish")
    if isinstance(target, str) and re.fullmatch(r"[0-9a-f]{40}", target):
        refs.append(target)
    for ref in refs:
        payload = gh_optional_json(gh, repo, f"commits/{ref}")
        if not isinstance(payload, dict):
            continue
        commit = payload.get("sha")
        parents = payload.get("parents") or []
        if isinstance(commit, str) and parents:
            return parents[0].get("sha")
    if tag:
        try:
            return rev_parse(root, f"{tag}^")
        except ReleaseError:
            return None
    return None


def compute_plan(
    root: Path,
    repo: str,
    channel: str,
    source: str,
    *,
    gh: str,
    cliff: str,
    explicit_version: str | None = None,
) -> dict:
    if channel not in ("beta", "stable"):
        raise ReleaseError("--channel must be beta or stable")
    if not re.fullmatch(r"[0-9a-f]{40}", source):
        raise ReleaseError("--sha must be a full 40-character commit")
    proc = subprocess.run(
        ["git", "-C", str(root), "merge-base", "--is-ancestor", source, "origin/main"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise ReleaseError("the release source must be on main")

    declared = cargo_version(root, source)
    tags = git_tags(root)
    stable_tags: dict[str, tuple[int, int, int]] = {}
    beta_tags: dict[str, dict[int, str]] = {}
    for tag in tags:
        parsed = parse_tag(tag)
        if not parsed:
            continue
        kind, parts, number = parsed
        version = version_text(parts)
        if kind == "stable":
            stable_tags[version] = parts
        else:
            beta_tags.setdefault(version, {})[number or 0] = tag

    published = releases(gh, repo)
    published_stable = latest_release(published, stable=True)
    drafts = [item for item in published if item.get("draft")]
    published_stable_version = (
        version_text(release_version(published_stable)) if published_stable else None
    )
    beta_base_versions = {
        version_text(release_version(item))
        for item in published
        if not item.get("draft") and item.get("prerelease") and release_version(item)
    }
    beta_base_versions.update(beta_tags)

    stable_floor_candidates = [declared, *stable_tags]
    if published_stable_version:
        stable_floor_candidates.append(published_stable_version)
    stable_floor = max(
        stable_floor_candidates, key=lambda value: parse_stable(value) or (0, 0, 0)
    )

    beta_base = (
        max(beta_base_versions, key=lambda value: parse_stable(value) or (0, 0, 0))
        if beta_base_versions
        else None
    )
    floor = stable_floor
    if beta_base and (parse_stable(beta_base) or (0, 0, 0)) > (
        parse_stable(floor) or (0, 0, 0)
    ):
        floor = beta_base

    if stable_floor in stable_tags:
        changelog_base_ref = rev_parse(root, f"v{stable_floor}")
        version_base_sha = reachable_baseline(root, f"v{stable_floor}", source)
    elif stable_floor == declared:
        migration = load_migration(root)
        validate_migration(root, migration, declared, source)
        version_base_sha = migration["sha"]
        changelog_base_ref = migration["sha"]
    else:
        raise ReleaseError(f"no commit establishes the stable floor {stable_floor}")

    next_stable = bumped_version(
        root,
        source,
        version_base_sha,
        stable_floor,
        cliff=cliff,
    )
    next_stable_parts = parse_stable(next_stable)
    floor_parts = parse_stable(floor) or (0, 0, 0)
    if next_stable_parts is None or next_stable_parts < floor_parts:
        next_stable = version_text(floor_parts)
    no_new_stable_commits = parse_stable(next_stable) == parse_stable(stable_floor)

    previous_stable_tag = release_tag(published_stable) if published_stable else None
    previous_stable_source = (
        rev_parse(root, previous_stable_tag) if previous_stable_tag else None
    )
    notes_release = (
        published_stable if channel == "stable" else latest_release(published, stable=False)
    )
    if notes_release and release_tag(notes_release):
        notes_base_sha = rev_parse(root, release_tag(notes_release))
        notes_base_tag = release_tag(notes_release)
    else:
        notes_base_sha = git(root, "rev-list", "--max-parents=0", source).splitlines()[0].strip()
        notes_base_tag = None

    if channel == "stable":
        version = explicit_version or next_stable
        if not SEMVER_RE.fullmatch(version):
            raise ReleaseError("an explicit stable version must be X.Y.Z")
        if version != next_stable:
            raise ReleaseError(
                f"explicit version {version} disagrees with the derived version {next_stable}"
            )
        tag = f"v{version}"
    else:
        base_parts = parse_stable(next_stable)
        if base_parts is None:
            raise ReleaseError(f"invalid beta base {next_stable}")
        reserved = beta_tags.get(next_stable, {})
        next_number = max(reserved, default=0) + 1
        version = explicit_version or f"{next_stable}-beta.{next_number}"
        match = re.fullmatch(r"([0-9]+\.[0-9]+\.[0-9]+)-beta\.([1-9][0-9]*)", version)
        if not match or match.group(1) != next_stable:
            raise ReleaseError(
                f"an explicit beta version must be {next_stable}-beta.N, got {version}"
            )
        number = int(match.group(2))
        if number < next_number and f"v{version}" not in {
            tag for tag in tags if parse_tag(tag)
        }:
            raise ReleaseError(f"beta number {number} is already reserved")
        tag = f"v{version}"

    active = None
    blocker = None
    published_tags = {release_tag(item) for item in published if not item.get("draft")}
    if tag in published_tags:
        blocker = f"tag {tag} is already published and immutable"
    if len(drafts) > 1:
        blocker = (
            "more than one active draft candidate: "
            + ", ".join(release_tag(item) for item in drafts)
            + "; publish or abandon them before a new cut"
        )
    else:
        for draft in drafts:
            draft_tag = release_tag(draft)
            draft_source_sha = draft_source(gh, repo, draft, root)
            resumable = bool(
                draft_source_sha == source
                and draft.get("prerelease") == (channel == "beta")
            )
            active = {
                "id": draft.get("id"),
                "tag": draft_tag,
                "source": draft_source_sha,
                "resumable": resumable,
            }
            if resumable:
                version = draft_tag.removeprefix("v")
                tag = draft_tag
            else:
                blocker = (
                    f"draft {draft_tag} is already active; publish it or abandon it "
                    "before a new cut"
                )
            break

    if not blocker:
        latest_channel_release = (
            published_stable if channel == "stable" else latest_release(published, stable=False)
        )
        selected = channel_tag(gh, repo, channel)
        if (
            latest_channel_release
            and selected
            and release_tag(latest_channel_release) != selected
        ):
            blocker = (
                f"the {channel} channel still selects {selected}, not "
                f"{release_tag(latest_channel_release)}; run publish to reconcile"
            )

    if (
        tag in tags
        and not (active and active.get("resumable") and active.get("tag") == tag)
    ):
        blocker = f"tag {tag} is already reserved; omit --version or choose the next number"

    if (
        no_new_stable_commits
        and not blocker
        and not (active and active.get("resumable") and active.get("tag") == tag)
    ):
        raise ReleaseError(
            f"no releasable commits since {stable_floor}; refusing to cut an empty release"
        )

    return {
        "schema": 1,
        "channel": channel,
        "source_sha": source,
        "version_floor": floor,
        "stable_floor": stable_floor,
        "version_base_sha": version_base_sha,
        "version": version,
        "tag": tag,
        "next_stable": next_stable,
        "previous_stable_tag": previous_stable_tag,
        "previous_stable_source_sha": previous_stable_source,
        "notes_base_sha": notes_base_sha,
        "notes_base_tag": notes_base_tag,
        "changelog_base_ref": changelog_base_ref,
        "reserved_beta": max(beta_tags.get(next_stable, {}), default=0),
        "active_draft": active,
        "blocked_reason": blocker,
    }


def cliff_output(
    root: Path,
    clone: Path,
    source: str,
    base: str,
    tag: str,
    *,
    cliff: str,
    body_file: Path | None = None,
    offline: bool,
    repo: str,
) -> str:
    cmd = [
        cliff,
        "--config",
        str(root / "cliff.toml"),
        "--workdir",
        str(clone),
        f"{base}..{source}",
        "--tag",
        tag,
    ]
    if body_file:
        cmd.extend(["--body-file", str(body_file), "--strip", "all"])
    if offline:
        cmd.append("--offline")
    else:
        cmd.extend(["--github-repo", repo])
        token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
        if token:
            cmd.extend(["--github-token", token])
    rendered = run(cmd).strip()
    # git-cliff's loop templates leave a blank line between consecutive bullets. Keep the
    # spacing around headings and sections, but make each list compact.
    return re.sub(r"(?m)^([*-] [^\n]*)\n\n(?=[*-] )", r"\1\n", rendered)


def read_highlights(root: Path, source: str, version: str) -> str:
    for path in (f"docs/releases/{version}.md", f"docs/releases/{version.split('-', 1)[0]}.md"):
        try:
            return git_show(root, source, path).strip()
        except ReleaseError:
            continue
    return ""


def compose_body(
    *,
    channel: str,
    repo: str,
    version: str,
    tag: str,
    source: str,
    previous_tag: str | None,
    changes: str,
    highlights: str,
) -> str:
    owner_repo = repo
    compare = (
        f"https://github.com/{owner_repo}/compare/"
        f"{previous_tag or source}...{tag}"
    )
    if channel == "stable":
        header = (
            f"# ZeroDeck {tag}\n\n"
            f"`Stable` · {datetime.date.today().isoformat()} · "
            f"[Changelog](https://github.com/{owner_repo}/blob/{tag}/CHANGELOG.md) · "
            f"[Compare]({compare})\n"
        )
        update = (
            "## ⬆️ Update\n\n"
            "```bash\nsudo zerodeckctl update --apply\n```\n\n"
            "Stable follows the signed `stable` channel; rollback stays offline.\n"
        )
        warning = ""
    else:
        header = (
            f"# 🧪 ZeroDeck {tag}\n\n"
            f"`Pre-release` · Testing · base {version.split('-', 1)[0]} · "
            f"previous {previous_tag or 'none'} · [Compare]({compare})\n"
        )
        warning = (
            "> ⚠️ This is a Beta. It is not a Stable release, never moves the Stable channel, "
            "and is not recommended for daily use.\n\n"
        )
        update = (
            "## 🧪 Opt in\n\n"
            "```bash\ninstall.sh --channel testing\n"
            "sudo zerodeckctl upgrade --channel testing\n```\n"
        )
    parts = [header, warning]
    if highlights:
        parts.extend(["## ✨ Highlights\n", highlights, ""])
    if changes:
        # The release commit and automation commits are authored by bots; they are not people.
        changes = re.sub(
            r"(?m)^- @[^\n]*\[bot\](?: \(first contribution\))?\n?", "", changes
        )
        # Do not leave an empty contributors heading when every account was a bot.
        if "## 👥 Contributors" in changes:
            before, _, contributors = changes.partition("## 👥 Contributors")
            if not re.search(r"(?m)^- @", contributors):
                changes = before.rstrip()
        parts.extend([changes, ""])
    parts.extend(
        [
            update,
            "## 📦 Assets\n",
            "<!-- zerodeck-assets -->",
            "",
            "## ✅ Verification\n",
            "- Immutable GitHub Release with build provenance attestations.",
            "- Packaged-archive lifecycle tests on the exact draft bytes.",
            f"- Qualification profile: `{'full' if channel == 'stable' else 'pr'}`.",
            "",
        ]
    )
    return re.sub(r"\n{3,}", "\n\n", "\n".join(parts)).rstrip() + "\n"


def changelog_entry(
    *,
    repo: str,
    version: str,
    previous_ref: str,
    sections: str,
) -> str:
    compare = f"https://github.com/{repo}/compare/{previous_ref}...v{version}"
    return (
        f"## [{version}]({compare}) ({datetime.date.today().isoformat()})\n\n"
        f"{sections}\n"
    )


def prepend_changelog(base: str, entry: str) -> str:
    lines = base.splitlines()
    if lines and lines[0].startswith("# Changelog"):
        header = lines[0] + "\n\n"
        rest = "\n".join(lines[1:]).lstrip("\n")
    else:
        header = "# Changelog\n\n"
        rest = base.lstrip("\n")
    return header + entry.rstrip() + "\n\n" + rest


def find_draft(gh: str, repo: str, *, tag: str | None, channel: str | None) -> dict:
    drafts = [item for item in releases(gh, repo) if item.get("draft")]
    if tag:
        drafts = [item for item in drafts if release_tag(item) == tag]
    if channel:
        drafts = [
            item
            for item in drafts
            if bool(item.get("prerelease")) == (channel == "beta")
        ]
    if not drafts:
        raise ReleaseError("no active draft candidate was found")
    if len(drafts) > 1:
        names = ", ".join(release_tag(item) for item in drafts)
        raise ReleaseError(f"more than one active draft candidate: {names}")
    return drafts[0]


def release_assets(release: dict) -> list[dict]:
    assets = release.get("assets") or []
    return [asset for asset in assets if isinstance(asset, dict)]


def asset_named(release: dict, name: str) -> dict | None:
    for asset in release_assets(release):
        if asset.get("name") == name:
            return asset
    return None


def download_asset(gh: str, repo: str, asset_id: int, destination: Path) -> None:
    data = subprocess.run(
        [
            gh,
            "api",
            f"repos/{repo}/releases/assets/{asset_id}",
            "-H",
            "Accept: application/octet-stream",
        ],
        capture_output=True,
    )
    if data.returncode != 0:
        raise ReleaseError(f"cannot download release asset {asset_id}")
    destination.write_bytes(data.stdout)


def verify_manifest_provenance(
    root: Path, gh: str, repo: str, path: Path, tag: str, source_sha: str
) -> None:
    proc = subprocess.run(
        [
            "bash",
            str(root / "deploy/update/provenance.sh"),
            "verify-build",
            "--repo",
            repo,
            "--file",
            str(path),
            "--tag",
            tag,
            "--source-sha",
            source_sha,
            "--source-ref",
            f"refs/tags/{tag}",
            "--gh",
            gh,
        ],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        raise ReleaseError(f"candidate.json build provenance is not verified: {detail}")


def qualification_allowlisted(
    root: Path, tag: str, source_sha: str, manual_sha256: str, managed_sha256: str, profile: str
) -> bool:
    """Whether an explicit historical allowlist entry authorizes this exact release."""
    try:
        document = json.loads(
            (root / "deploy/update/qualification-allowlist.json").read_text(encoding="utf-8")
        )
    except (OSError, json.JSONDecodeError):
        return False
    if not isinstance(document, dict) or document.get("schema") != 1:
        return False
    for entry in document.get("releases") or []:
        if not isinstance(entry, dict):
            continue
        if (
            entry.get("tag") == tag
            and entry.get("sourceSha") == source_sha
            and entry.get("manualSha256") == manual_sha256
            and entry.get("managedSha256") == managed_sha256
            and entry.get("profile") == profile
        ):
            return True
    return False


def download_manifest(
    gh: str, repo: str, release: dict, work: Path
) -> tuple[Path, dict]:
    asset = asset_named(release, "candidate.json")
    if asset is None:
        raise ReleaseError(f"{release_tag(release)} has no candidate.json")
    work.mkdir(parents=True, exist_ok=True)
    path = work / "candidate-published.json"
    download_asset(gh, repo, int(asset["id"]), path)
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as error:
        raise ReleaseError(f"candidate.json is not valid JSON: {error}") from error
    if not isinstance(manifest, dict):
        raise ReleaseError("candidate.json is not an object")
    return path, manifest


def cmd_candidate_verify(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    release = None
    if args.release_id:
        release = gh_optional_json(args.gh, args.repo, f"releases/{args.release_id}")
    if not isinstance(release, dict):
        for item in releases(args.gh, args.repo):
            if release_tag(item) == args.tag:
                release = item
                break
    if not isinstance(release, dict):
        raise ReleaseError(f"release {args.tag} not found")
    tag = release_tag(release)
    if args.tag and tag != args.tag:
        raise ReleaseError(f"release id names {tag}, expected {args.tag}")
    args.tag = tag
    if bool(release.get("prerelease")) != (args.channel == "beta"):
        raise ReleaseError(f"{tag} does not belong to the {args.channel} channel")
    if not release.get("draft"):
        if release.get("immutable") is not True:
            raise ReleaseError(f"{tag} is published but not immutable")
        if args.operation != "publish":
            raise ReleaseError(f"{tag} is already published; only reconcile can run")
        manifest_path, manifest = download_manifest(args.gh, args.repo, release, Path(args.work_dir))
        verify_manifest_provenance(
            root, args.gh, args.repo, manifest_path, tag, args.source_sha
        )
        expected_profile = "full" if args.channel == "stable" else "pr"
        if (
            manifest.get("schema") != 1
            or manifest.get("tag") != tag
            or manifest.get("channel") != args.channel
            or int(manifest.get("releaseId", -1)) != int(release.get("id", -1))
            or manifest.get("qualificationProfile") != expected_profile
        ):
            raise ReleaseError("published candidate.json does not match the release")
        assets = manifest.get("assets") or {}
        manual = assets.get(f"zerodeck-{tag}-linux-x86_64.tar.gz") or {}
        managed = assets.get(f"zerodeck-{tag}-linux-x86_64.managed.tar.gz") or {}
        return _write_candidate(
            args,
            {
                "state": "published",
                "needs_build": 0,
                "needs_qualify": 0,
                "version": tag.removeprefix("v"),
                "image_digest": manifest.get("imageDigest", ""),
                "manual_sha256": manual.get("sha256", ""),
                "managed_sha256": managed.get("sha256", ""),
                "profile": expected_profile,
            },
        )
    target = release.get("target_commitish")
    if (
        isinstance(target, str)
        and re.fullmatch(r"[0-9a-f]{40}", target)
        and target != args.source_sha
    ):
        raise ReleaseError(f"draft {tag} targets {target}, expected {args.source_sha}")

    work = Path(args.work_dir)
    work.mkdir(parents=True, exist_ok=True)
    candidate_asset = asset_named(release, "candidate.json")
    if candidate_asset is None:
        if args.operation == "publish":
            raise ReleaseError(f"draft {tag} has no candidate.json; run prepare first")
        if release_assets(release):
            raise ReleaseError(
                f"draft {tag} has assets but no candidate.json; abandon it instead of rebuilding"
            )
        return _write_candidate(
            args,
            {
                "state": "draft",
                "needs_build": 1,
                "needs_qualify": 1,
                "version": tag.removeprefix("v"),
                "image_digest": "",
                "manual_sha256": "",
                "managed_sha256": "",
                "profile": "full" if args.channel == "stable" else "pr",
            },
        )
    manifest_path = work / "candidate.json"
    download_asset(args.gh, args.repo, int(candidate_asset["id"]), manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    verify_manifest_provenance(
        root, args.gh, args.repo, manifest_path, tag, args.source_sha
    )
    assets = manifest.get("assets")
    if not isinstance(assets, dict):
        raise ReleaseError("candidate.json has no asset table")
    required = {
        f"zerodeck-{tag}-linux-x86_64.tar.gz",
        f"zerodeck-{tag}-linux-x86_64.managed.tar.gz",
        "SHA256SUMS.txt",
        "install.sh",
        "install.sh.sha256",
        "ZeroDeck-Install.desktop",
        "zerodeck-install-linux-x86_64",
    }
    for name in required:
        declared = assets.get(name)
        actual = asset_named(release, name)
        if not isinstance(declared, dict) or actual is None:
            raise ReleaseError(f"candidate.json or draft is missing {name}")
        if actual.get("size") not in (None, declared.get("size")):
            raise ReleaseError(f"draft asset size differs from candidate.json: {name}")
    expected_profile = "full" if args.channel == "stable" else "pr"
    if manifest.get("schema") != 1:
        raise ReleaseError("candidate.json is not schema 1")
    for key, expected in (
        ("tag", tag),
        ("version", tag.removeprefix("v")),
        ("channel", args.channel),
        ("sourceSha", args.source_sha),
        ("releaseSha", args.source_sha),
        ("qualificationProfile", expected_profile),
    ):
        if manifest.get(key) != expected:
            raise ReleaseError(
                f"candidate.json {key} is {manifest.get(key)!r}, expected {expected!r}"
            )
    if int(manifest.get("releaseId", -1)) != int(args.release_id):
        raise ReleaseError("candidate.json names a different release id")

    managed = assets[f"zerodeck-{tag}-linux-x86_64.managed.tar.gz"]
    managed_asset = asset_named(release, f"zerodeck-{tag}-linux-x86_64.managed.tar.gz")
    managed_path = work / managed_asset["name"]
    download_asset(args.gh, args.repo, int(managed_asset["id"]), managed_path)
    import hashlib

    if hashlib.sha256(managed_path.read_bytes()).hexdigest() != managed.get("sha256"):
        raise ReleaseError("the draft managed archive does not match candidate.json")
    source_ref = f"refs/tags/{tag}"
    verified = subprocess.run(
        [
            "bash",
            str(root / "deploy/update/provenance.sh"),
            "verify-qualification",
            "--repo",
            args.repo,
            "--file",
            str(managed_path),
            "--tag",
            tag,
            "--source-ref",
            source_ref,
            "--profile",
            expected_profile,
            "--gh",
            args.gh,
        ],
        capture_output=True,
        text=True,
    )
    needs_qualify = 0 if verified.returncode == 0 else 1
    manual = assets[f"zerodeck-{tag}-linux-x86_64.tar.gz"]
    if needs_qualify and qualification_allowlisted(
        root,
        tag,
        args.source_sha,
        manual.get("sha256", ""),
        managed.get("sha256", ""),
        expected_profile,
    ):
        needs_qualify = 0
    if needs_qualify and args.operation == "publish":
        raise ReleaseError(
            f"{tag} has no verified release-qualification/v2 evidence; run prepare first"
        )
    return _write_candidate(
        args,
        {
            "state": "draft",
            "needs_build": 0,
            "needs_qualify": needs_qualify,
            "version": tag.removeprefix("v"),
            "image_digest": manifest.get("imageDigest", ""),
            "manual_sha256": manual.get("sha256", ""),
            "managed_sha256": managed.get("sha256", ""),
            "profile": expected_profile,
        },
    )


def _write_candidate(args: argparse.Namespace, payload: dict) -> int:
    payload = {"tag": args.tag, **payload}
    if args.output:
        Path(args.output).write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    else:
        sys.stdout.write(json.dumps(payload, indent=2) + "\n")
    return 0


def dispatch(
    gh: str,
    repo: str,
    *,
    tag: str,
    release_id: int,
    channel: str,
    operation: str,
) -> dict:
    payload = {
        "ref": tag,
        "inputs": {
            "tag": tag,
            "release_id": str(release_id),
            "channel": channel,
            "operation": operation,
        },
        "return_run_details": True,
    }
    proc = subprocess.run(
        [
            gh,
            "api",
            "--method",
            "POST",
            f"repos/{repo}/actions/workflows/release-pipeline.yml/dispatches",
            "--input",
            "-",
        ],
        input=json.dumps(payload),
        text=True,
        capture_output=True,
    )
    if proc.returncode != 0:
        raise ReleaseError(f"workflow dispatch failed: {(proc.stderr or proc.stdout).strip()}")
    if proc.stdout.strip():
        try:
            return json.loads(proc.stdout)
        except json.JSONDecodeError:
            pass
    return {}


def cmd_plan(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    source = args.sha or git(root, "rev-parse", "origin/main").strip()
    plan = compute_plan(
        root,
        args.repo,
        args.channel,
        source,
        gh=args.gh,
        cliff=args.cliff,
        explicit_version=args.version,
    )
    output = json.dumps(plan, indent=2) + "\n"
    if args.output:
        Path(args.output).write_text(output, encoding="utf-8")
    else:
        sys.stdout.write(output)
    return 0


def cmd_candidate(args: argparse.Namespace) -> int:
    draft = find_draft(args.gh, args.repo, tag=args.tag, channel=args.channel)
    tag = release_tag(draft)
    root = Path(args.root).resolve()
    try:
        source = rev_parse(root, f"{tag}^")
    except ReleaseError:
        source = None
    payload = {
        "id": draft.get("id"),
        "tag": tag,
        "version": tag.removeprefix("v"),
        "channel": "beta" if draft.get("prerelease") else "stable",
        "source_sha": source,
        "draft": True,
    }
    sys.stdout.write(json.dumps(payload, indent=2) + "\n")
    return 0


def asset_table(dist: Path, tag: str) -> dict[str, dict[str, object]]:
    names = [
        "zerodeck-{tag}-linux-x86_64.tar.gz",
        "zerodeck-{tag}-linux-x86_64.managed.tar.gz",
        "install.sh",
        "install.sh.sha256",
        "ZeroDeck-Install.desktop",
        "zerodeck-install-linux-x86_64",
        "SHA256SUMS.txt",
    ]
    result: dict[str, dict[str, object]] = {}
    for pattern in names:
        name = pattern.format(tag=tag)
        path = dist / name
        if not path.is_file():
            if name == "SHA256SUMS.txt":
                continue
            raise ReleaseError(f"missing release asset: {path}")
        import hashlib

        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        result[name] = {"sha256": digest, "size": path.stat().st_size}
    return result


def cmd_assets(args: argparse.Namespace) -> int:
    result = asset_table(Path(args.dist), args.tag)
    Path(args.output).write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    return 0


def cmd_manifest(args: argparse.Namespace) -> int:
    dist = Path(args.dist)
    assets = asset_table(dist, args.tag)
    manifest = {
        "schema": 1,
        "tag": args.tag,
        "version": args.version,
        "channel": args.channel,
        "releaseId": int(args.release_id),
        "sourceSha": args.source_sha,
        "releaseSha": args.release_sha,
        "buildId": args.build_id,
        "imageDigest": args.image_digest,
        "qualificationProfile": args.profile,
        "assets": assets,
    }
    Path(args.output).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return 0


def cmd_body(args: argparse.Namespace) -> int:
    body = Path(args.input).read_text(encoding="utf-8")
    assets = json.loads(Path(args.assets).read_text(encoding="utf-8")) if args.assets else {}
    rows = ["| Asset | Size | SHA-256 |", "|---|---|---|"]
    for name in sorted(assets):
        item = assets[name]
        rows.append(f"| `{name}` | {item['size']} | `{item['sha256']}` |")
    table = "\n".join(rows) if assets else "_Assets are attached by CI._"
    body = body.replace("<!-- zerodeck-assets -->", table)
    Path(args.output).write_text(body.rstrip() + "\n", encoding="utf-8")
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    release = None
    if args.release_id:
        release = gh_optional_json(args.gh, args.repo, f"releases/{args.release_id}")
    if not isinstance(release, dict):
        release = gh_optional_json(args.gh, args.repo, f"releases/tags/{args.tag}")
    if not isinstance(release, dict):
        for item in releases(args.gh, args.repo):
            if release_tag(item) == args.tag:
                release = item
                break
    if not isinstance(release, dict):
        raise ReleaseError(f"release {args.tag} not found")
    published = not release.get("draft")
    immutable = bool(release.get("immutable"))
    if args.operation in ("release", "publish") and (not published or not immutable):
        raise ReleaseError(
            f"release {args.tag} is not published and immutable "
            f"(draft={release.get('draft')}, immutable={release.get('immutable')})"
        )
    if args.operation == "prepare":
        if published:
            raise ReleaseError(f"prepare left {args.tag} published")
        names = {asset.get("name") for asset in release.get("assets", [])}
        if "candidate.json" not in names:
            raise ReleaseError(f"prepare left {args.tag} without candidate.json")
    if args.operation in ("release", "publish"):
        selected = channel_tag(args.gh, args.repo, args.channel)
        if selected != args.tag:
            raise ReleaseError(
                f"the {args.channel} channel selects {selected}, expected {args.tag}"
            )
    print(
        f"release: {args.tag} satisfies {args.operation} postconditions "
        f"(draft={release.get('draft')}, immutable={release.get('immutable')})"
    )
    return 0


def find_published(gh: str, repo: str, *, tag: str | None, channel: str) -> dict:
    items = [item for item in releases(gh, repo) if not item.get("draft")]
    if tag:
        items = [item for item in items if release_tag(item) == tag]
    items = [
        item for item in items if bool(item.get("prerelease")) == (channel == "beta")
    ]
    if not items:
        raise ReleaseError("no published release candidate was found")
    if tag:
        return items[0]
    return max(items, key=release_key)


def cmd_cut(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    if args.operation == "publish":
        requested_tag = args.tag
        if not requested_tag and args.version:
            requested_tag = f"v{args.version.removeprefix('v')}"
        try:
            candidate = find_draft(
                args.gh, args.repo, tag=requested_tag, channel=args.channel
            )
        except ReleaseError as error:
            if "no active draft candidate" not in str(error):
                raise
            candidate = find_published(
                args.gh, args.repo, tag=requested_tag, channel=args.channel
            )
        tag = release_tag(candidate)
        info = dispatch(
            args.gh,
            args.repo,
            tag=tag,
            release_id=int(candidate["id"]),
            channel=args.channel,
            operation="publish",
        )
        sys.stdout.write(
            json.dumps({"tag": tag, "release_id": candidate["id"], **info}) + "\n"
        )
        return 0

    source = args.sha or git(root, "rev-parse", "origin/main").strip()
    plan = compute_plan(
        root,
        args.repo,
        args.channel,
        source,
        gh=args.gh,
        cliff=args.cliff,
        explicit_version=args.version,
    )
    if plan.get("blocked_reason"):
        raise ReleaseError(str(plan["blocked_reason"]))
    tag = plan["tag"]
    version = plan["version"]
    if plan.get("active_draft") and plan["active_draft"].get("resumable"):
        draft = plan["active_draft"]
        info = dispatch(
            args.gh,
            args.repo,
            tag=tag,
            release_id=int(draft["id"]),
            channel=args.channel,
            operation=args.operation,
        )
        sys.stdout.write(
            json.dumps(
                {
                    "tag": tag,
                    "version": version,
                    "release_id": draft["id"],
                    "resumed": True,
                    **info,
                }
            )
            + "\n"
        )
        return 0

    tmp = Path(tempfile.mkdtemp(prefix="zerodeck-cut-"))
    try:
        clone = tmp / "clone"
        run(["git", "clone", "--quiet", str(root), str(clone)])
        run(["git", "-C", str(clone), "checkout", "--quiet", source])
        run(
            [
                "bash",
                str(root / "deploy/update/bump-release-version.sh"),
                str(clone),
                version,
            ]
        )
        if args.channel == "stable":
            base_changelog = git_show(root, plan["changelog_base_ref"], "CHANGELOG.md")
            top = changelog_top(root, plan["changelog_base_ref"])
            previous_ref = (
                f"v{top}"
                if top and tag_exists(root, f"v{top}")
                else plan["changelog_base_ref"]
            )
            sections = cliff_output(
                root,
                clone,
                source,
                plan["version_base_sha"],
                tag,
                cliff=args.cliff,
                offline=args.offline,
                repo=args.repo,
            )
            entry = changelog_entry(
                repo=args.repo,
                version=version,
                previous_ref=previous_ref,
                sections=sections,
            )
            (clone / "CHANGELOG.md").write_text(
                prepend_changelog(base_changelog, entry), encoding="utf-8"
            )
        changes = cliff_output(
            root,
            clone,
            source,
            plan["notes_base_sha"],
            tag,
            cliff=args.cliff,
            body_file=root / "deploy/update/release-notes/body.md.tera",
            offline=args.offline,
            repo=args.repo,
        )
        highlights = read_highlights(root, source, version)
        body = compose_body(
            channel=args.channel,
            repo=args.repo,
            version=version,
            tag=tag,
            source=source,
            previous_tag=plan["notes_base_tag"],
            changes=changes,
            highlights=highlights,
        )
        allowed = set(MARKERS)
        if args.channel == "stable":
            allowed.add("CHANGELOG.md")
        changed = {
            line.strip()
            for line in git(clone, "diff", "--name-only").splitlines()
            if line.strip()
        }
        if changed != allowed:
            raise ReleaseError(
                "the release commit changed unexpected files: "
                + ", ".join(sorted(changed))
            )
        run(["git", "-C", str(clone), "add", *sorted(allowed)])
        run(
            [
                "git",
                "-C",
                str(clone),
                "-c",
                "user.name=github-actions[bot]",
                "-c",
                "user.email=41898282+github-actions[bot]@users.noreply.github.com",
                "commit",
                "--quiet",
                "-m",
                f"chore(release): cut {tag}",
                "-m",
                "Generated by release.py: version markers, lockfiles and changelog only.",
            ]
        )
        commit = git(clone, "rev-parse", "HEAD").strip()
        # A lightweight tag is the release identity. GitHub's draft-release API does not attach an
        # annotated tag object to a new draft; it creates an `untagged-*` placeholder instead.
        run(["git", "-C", str(clone), "tag", tag])
        remote = git(root, "remote", "get-url", "origin").strip()
        # The tag is the only remote identity of a release commit. GitHub's draft API keeps the
        # requested tag_name as long as every later draft PATCH resends it (see
        # publish-release.sh): a body-only PATCH replaces it with an `untagged-*` placeholder whose
        # publication would create an immutable release under the wrong tag.
        push = [
            "git",
            "-C",
            str(clone),
            "push",
            "--quiet",
            "--atomic",
            remote,
            f"refs/tags/{tag}",
        ]
        token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
        if token and remote.startswith("https://github.com/"):
            auth = base64.b64encode(f"x-access-token:{token}".encode()).decode()
            push = [
                "git",
                "-C",
                str(clone),
                "-c",
                f"http.extraheader=AUTHORIZATION: basic {auth}",
                "push",
                "--quiet",
                "--atomic",
                remote,
                f"refs/tags/{tag}",
            ]
        run(push)
        # Wait for the API to observe the pushed tag before creating the draft.
        for _ in range(15):
            if isinstance(gh_optional_json(args.gh, args.repo, f"git/ref/tags/{tag}"), dict):
                break
            time.sleep(1)
        else:
            raise ReleaseError(f"tag {tag} was pushed but is not visible through the GitHub API")

        release_payload = {
            "tag_name": tag,
            "target_commitish": commit,
            "name": tag,
            "body": body,
            "draft": True,
            "prerelease": args.channel == "beta",
        }
        created = json.loads(
            run(
                [
                    args.gh,
                    "api",
                    "--method",
                    "POST",
                    f"repos/{args.repo}/releases",
                    "--input",
                    "-",
                ],
                input_text=json.dumps(release_payload),
            )
        )
        release_id = created.get("id")
        if not isinstance(release_id, int):
            raise ReleaseError("draft creation returned no numeric release id")
        if created.get("tag_name") != tag:
            subprocess.run(
                [
                    args.gh,
                    "api",
                    "--method",
                    "DELETE",
                    f"repos/{args.repo}/releases/{release_id}",
                ],
                capture_output=True,
            )
            subprocess.run(
                [
                    args.gh,
                    "api",
                    "--method",
                    "DELETE",
                    f"repos/{args.repo}/git/refs/tags/{tag}",
                ],
                capture_output=True,
            )
            raise ReleaseError(
                f"GitHub attached {created.get('tag_name')!r} to the draft instead of {tag!r}; "
                "the draft and tag were removed, retry the cut"
            )
        info = dispatch(
            args.gh,
            args.repo,
            tag=tag,
            release_id=release_id,
            channel=args.channel,
            operation=args.operation,
        )
        sys.stdout.write(
            json.dumps(
                {
                    "tag": tag,
                    "version": version,
                    "release_id": release_id,
                    "source_sha": source,
                    "resumed": False,
                    **info,
                }
            )
            + "\n"
        )
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--root", default=".")
    parser.add_argument("--gh", default=os.environ.get("GH_BIN", "gh"))
    parser.add_argument("--cliff", default=os.environ.get("GIT_CLIFF_BIN", "git-cliff"))
    sub = parser.add_subparsers(dest="command", required=True)

    plan = sub.add_parser("plan")
    plan.add_argument("--channel", required=True, choices=["beta", "stable"])
    plan.add_argument("--sha")
    plan.add_argument("--version")
    plan.add_argument("--output")
    plan.set_defaults(func=cmd_plan)

    candidate = sub.add_parser("candidate")
    candidate.add_argument("--channel", choices=["beta", "stable"])
    candidate.add_argument("--tag")
    candidate.add_argument("--release-id")
    candidate.add_argument("--operation", choices=["release", "prepare", "publish"])
    candidate.add_argument("--source-sha")
    candidate.add_argument("--work-dir", default="/tmp/zerodeck-candidate")
    candidate.add_argument("--output")
    candidate.add_argument("--verify", action="store_true")
    candidate.set_defaults(func=cmd_candidate)

    cut = sub.add_parser("cut")
    cut.add_argument("--channel", required=True, choices=["beta", "stable"])
    cut.add_argument("--operation", required=True, choices=["release", "prepare", "publish"])
    cut.add_argument("--sha")
    cut.add_argument("--version")
    cut.add_argument("--tag")
    cut.add_argument("--offline", action="store_true")
    cut.set_defaults(func=cmd_cut)

    assets = sub.add_parser("assets")
    assets.add_argument("--dist", required=True)
    assets.add_argument("--tag", required=True)
    assets.add_argument("--output", required=True)
    assets.set_defaults(func=cmd_assets)

    manifest = sub.add_parser("manifest")
    manifest.add_argument("--tag", required=True)
    manifest.add_argument("--version", required=True)
    manifest.add_argument("--channel", required=True, choices=["beta", "stable"])
    manifest.add_argument("--release-id", required=True)
    manifest.add_argument("--source-sha", required=True)
    manifest.add_argument("--release-sha", required=True)
    manifest.add_argument("--build-id", required=True)
    manifest.add_argument("--image-digest", required=True)
    manifest.add_argument("--profile", required=True, choices=["pr", "full"])
    manifest.add_argument("--dist", required=True)
    manifest.add_argument("--output", required=True)
    manifest.set_defaults(func=cmd_manifest)

    body = sub.add_parser("body")
    body.add_argument("--input", required=True)
    body.add_argument("--assets")
    body.add_argument("--output", required=True)
    body.set_defaults(func=cmd_body)

    verify = sub.add_parser("verify")
    verify.add_argument("--channel", required=True, choices=["beta", "stable"])
    verify.add_argument("--operation", required=True, choices=["release", "prepare", "publish"])
    verify.add_argument("--tag", required=True)
    verify.add_argument("--release-id")
    verify.set_defaults(func=cmd_verify)

    args = parser.parse_args(argv)
    try:
        if args.command == "candidate" and args.verify:
            return cmd_candidate_verify(args)
        return args.func(args)
    except ReleaseError as error:
        return die(str(error))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
