#!/usr/bin/env python3
"""Unit tests for tools/check-repo-rules.py using isolated repository fixtures."""

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import List

CHECKER = Path(__file__).resolve().with_name("check-repo-rules.py")


def _ci_yaml(jobs: List[str]) -> str:
    lines = ["name: CI", "on:", "  pull_request:", "jobs:"]
    for job in jobs:
        lines.extend(
            [
                f"  {job}:",
                "    runs-on: ubuntu-latest",
                "    steps:",
                "      - uses: actions/checkout@0000000000000000000000000000000000000000",
                "      - run: just check",
            ]
        )
    return "\n".join(lines) + "\n"


class RepoRulesTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="repo-rules-test-")
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name)
        self._write("justfile", "setup:\n\t@true\ncheck:\n\t@true\n")
        self._write(
            "hosts/python/pyproject.toml",
            '[project]\nname = "zerodeck-py-host"\ndependencies = []\n',
        )
        self._write(
            ".github/workflows/ci.yml",
            _ci_yaml(["blood", "infra", "python", "frontend", "docker"]),
        )
        self._write("docs/README.md", "# Docs\n")
        self._write("AGENTS.md", "")
        self._write("CONTRIBUTING.md", "")
        self._write("README.md", "")
        self._write("bench/README.md", "")
        self._write("tools/blood/README.md", "")

    def _write(self, relative: str, content: str) -> Path:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
        return path

    def _run(self) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(CHECKER), "--root", str(self.root)],
            capture_output=True,
            text=True,
            check=False,
        )

    def assert_rule(self, result: subprocess.CompletedProcess[str], rule: str, needle: str = "") -> None:
        output = result.stdout + result.stderr
        self.assertNotEqual(result.returncode, 0, output)
        self.assertIn(rule, output)
        if needle:
            self.assertIn(needle, output)

    def test_clean_fixture_passes(self) -> None:
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("check-repo-rules: ok", result.stdout)

    def test_lockfiles_outside_node_modules_rejected(self) -> None:
        for name in ("package-lock.json", "yarn.lock"):
            with self.subTest(name=name):
                self._write(f"frontend/{name}", "{}\n")
                self.assert_rule(self._run(), "lockfile-ban", f"frontend/{name}")
                (self.root / "frontend" / name).unlink()

    def test_lockfile_inside_node_modules_is_ignored(self) -> None:
        self._write("frontend/node_modules/pkg/package-lock.json", "{}\n")
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_pyproject_dependencies_must_be_empty(self) -> None:
        self._write(
            "hosts/python/pyproject.toml",
            '[project]\nname = "zerodeck-py-host"\ndependencies = ["requests"]\n',
        )
        self.assert_rule(self._run(), "pyproject-deps", "hosts/python/pyproject.toml")
        self._write("hosts/python/pyproject.toml", '[project]\nname = "zerodeck-py-host"\n')
        self.assert_rule(self._run(), "pyproject-deps", "dependencies")

    def test_ci_requires_every_job_id(self) -> None:
        for job in ("blood", "infra", "python", "frontend", "docker"):
            with self.subTest(job=job):
                remaining = [name for name in ("blood", "infra", "python", "frontend", "docker") if name != job]
                self._write(".github/workflows/ci.yml", _ci_yaml(remaining))
                self.assert_rule(self._run(), "ci-workflow", job)

    def test_ci_inline_tools_rejected(self) -> None:
        for command in (
            "blood check",
            "blood build daemon.main",
            "ruff check hosts/python",
            "pyright --project hosts/python",
            "pnpm exec biome check frontend",
            "pnpm exec playwright test",
            "pnpm --dir frontend exec oxlint src",
            "pnpm --dir frontend exec oxfmt --check .",
            "pnpm --dir frontend exec knip --no-gitignore",
            "pnpm --dir frontend exec depcruise --config .dependency-cruiser.cjs src",
            "pnpm --dir frontend exec vitest run",
            "pnpm --dir frontend exec tsc --noEmit",
            "pnpm --dir frontend exec vp lint",
            "vp test",
            "pagefind --site website/dist-blood",
            "shellcheck scripts/dev",
        ):
            with self.subTest(command=command):
                base = _ci_yaml(["blood", "infra", "python", "frontend", "docker"])
                modified = base.replace("      - run: just check\n", f"      - run: {command}\n", 1)
                self._write(".github/workflows/ci.yml", modified)
                self.assert_rule(self._run(), "ci-workflow", "inline")

    def test_ci_uses_names_and_comments_are_allowlisted(self) -> None:
        base = _ci_yaml(["blood", "infra", "python", "frontend", "docker"])
        modified = base.replace(
            "      - run: just check\n",
            "      # ruff, pyright, biome and playwright belong in just recipes\n"
            "      - name: ruff, pyright, biome, playwright\n"
            "        run: just check\n",
            1,
        )
        self._write(".github/workflows/ci.yml", modified)
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_ci_shell_comment_stripping_respects_quotes_and_escapes(self) -> None:
        base = _ci_yaml(["blood", "infra", "python", "frontend", "docker"])
        for command in (
            'echo "note #x"; blood check',
            "echo 'note #x'; blood build daemon.main",
            "echo \\#x; ruff check hosts/python",
        ):
            with self.subTest(command=command):
                modified = base.replace("      - run: just check\n", f"      - run: {command}\n", 1)
                self._write(".github/workflows/ci.yml", modified)
                self.assert_rule(self._run(), "ci-workflow", "inline")
        modified = base.replace(
            "      - run: just check\n",
            "      - run: echo \"note # is fine\" # blood check is only a comment\n",
            1,
        )
        self._write(".github/workflows/ci.yml", modified)
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_unknown_just_recipe_rejected(self) -> None:
        self._write("AGENTS.md", "Run `just missing-recipe` before finishing.\n")
        self.assert_rule(self._run(), "just-recipe-ref", "missing-recipe")
        self._write(
            "AGENTS.md",
            "Run `just setup`, `just check`, `just <recipe>`, `just ...` or `just --list`.\n",
        )
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_fenced_shell_just_references_are_checked(self) -> None:
        self._write(
            "AGENTS.md",
            "# Agents\n\n```bash\njust setup\nZERODECK_NATIVE=1 just check\n"
            "echo \"just not-a-recipe\"\n```\n\n```sh\njust --list\n```\n",
        )
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)
        self._write(
            "AGENTS.md",
            "# Agents\n\n```sh\njust missing-fenced\n```\n",
        )
        self.assert_rule(self._run(), "just-recipe-ref", "missing-fenced")

    def test_added_surfaces_are_scanned_for_just_references(self) -> None:
        for relative, content in (
            (".github/pull_request_template.md", "- [ ] Run `just missing-template`\n"),
            ("deploy/update/RELEASE.md", "```bash\njust missing-release\n```\n"),
            (".agents/skills/demo/SKILL.md", "Run `just missing-skill`.\n"),
        ):
            with self.subTest(path=relative):
                path = self._write(relative, content)
                result = self._run()
                self.assert_rule(result, "just-recipe-ref", relative)
                path.unlink()

    def test_private_recipe_reference_is_allowed(self) -> None:
        self._write("justfile", "setup:\n\t@true\ncheck:\n\t@true\n_hidden:\n\t@true\n")
        self._write("AGENTS.md", "Run `just _hidden` from tests.\n")
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_orphan_doc_rejected_and_meta_explicit_allowed(self) -> None:
        self._write("docs/guides/orphan.md", "# Orphan\n")
        self.assert_rule(self._run(), "orphan-doc", "docs/guides/orphan.md")
        self._write("docs/guides/meta.json", '{"title":"Guides","pages":["orphan"]}\n')
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_meta_wildcard_requires_directory_readme_link(self) -> None:
        self._write("docs/guides/meta.json", '{"title":"Guides","pages":["..."]}\n')
        self._write("docs/guides/orphan.md", "# Orphan\n")
        self.assert_rule(self._run(), "orphan-doc", "docs/guides/orphan.md")
        self._write("docs/guides/README.md", "# Guides\n\n[Orphan](orphan.md)\n")
        self._write("docs/README.md", "# Docs\n\n[Guides](guides/README.md)\n")
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)
        self._write("docs/guides/meta.json", '{"title":"Guides","pages":["*"]}\n')
        self._write("docs/guides/other.md", "# Other\n")
        self.assert_rule(self._run(), "orphan-doc", "docs/guides/other.md")
        self._write("docs/guides/README.md", "# Guides\n\n[Orphan](orphan.md) and [Other](other.md).\n")
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_linked_doc_is_not_orphan(self) -> None:
        self._write("docs/guides/page.md", "# Page\n")
        self._write("docs/README.md", "# Docs\n\n[Page](guides/page.md)\n")
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_debt_marker_ratchet(self) -> None:
        marker = "TO" + "DO"
        self._write("apps/example.blood", f"// {marker}(x) line\n")
        result = self._run()
        self.assert_rule(result, "todo-ratchet")
        self.assertIn("apps/example.blood:1", result.stderr)
        self._write(
            "apps/example.blood",
            f"// {marker}(tls_native) retired literal in a regression test\n"
            f'assert !contains(x, "{marker}(tls_native)")\n',
        )
        clean = self._run()
        self.assertEqual(clean.returncode, 0, clean.stderr)

    def test_banned_patterns_rejected(self) -> None:
        patterns = {
            "world-writable mode": "chmod 07" + "77 script.sh",
            "immutable-root disable command": "steamos-readonly " + "disable",
            "system package install command": "sudo pacman " + "-S pkg",
            "apt package install": "sudo apt " + "install pkg",
        }
        for index, (label, line) in enumerate(patterns.items(), 1):
            with self.subTest(label=label):
                path = self._write(f"scripts/example-{index}.sh", line + "\n")
                result = self._run()
                self.assert_rule(result, "banned-command", f"scripts/example-{index}.sh:1")
                path.unlink()

    def test_world_writable_pattern_requires_word_boundaries(self) -> None:
        self._write(
            "scripts/hash.sh",
            "echo abc0777def\necho 10777\necho deadbeef0777cafe\n",
        )
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)
        self._write("scripts/mode.sh", "chmod 07" + "77 script.sh\n")
        self.assert_rule(self._run(), "banned-command", "scripts/mode.sh:1")

    def test_negative_warnings_are_exempt(self) -> None:
        lines = [
            "> **Warning:** Do **not** run `steamos-readonly " + "disable` on SteamOS.",
            "Never run `pacman " + "-S` or `apt " + "install` on a Steam Deck.",
            "SteamOS does not need `steamos-readonly " + "disable`.",
            'assert_not_mentions "apt ' + 'install" "pacman"',
            "chmod 07" + "77 is forbidden; use 0755 instead.",
        ]
        self._write("docs/guides/safety.md", "\n".join(lines) + "\n")
        self._write("docs/README.md", "# Docs\n\n[Safety](guides/safety.md)\n")
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_unrelated_negation_does_not_exempt_positive_hit(self) -> None:
        lines = [
            "echo 'do not use' && sudo apt " + "install pkg",
            "true; sudo pacman " + "-S pkg",
            "Never do that. sudo apt " + "install pkg",
            "chmod 07" + "77 script.sh # never mind",
        ]
        for index, line in enumerate(lines, 1):
            with self.subTest(line=line):
                path = self._write(f"scripts/positive-{index}.sh", line + "\n")
                self.assert_rule(self._run(), "banned-command", f"scripts/positive-{index}.sh:1")
                path.unlink()


if __name__ == "__main__":
    unittest.main()
