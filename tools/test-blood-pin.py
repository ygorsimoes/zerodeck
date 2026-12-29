#!/usr/bin/env python3
"""Unit tests for tools/blood-pin.py (stdlib unittest only)."""

from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "tools" / "blood-pin.py"

SPEC = importlib.util.spec_from_file_location("blood_pin", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
blood_pin = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(blood_pin)

OLD_VERSION = "0.0.25"
NEW_VERSION = "0.0.26"
OLD_AMD64 = "1" * 64
OLD_ARM64 = "2" * 64
OLD_COMMIT = "3" * 40
NEW_AMD64 = "a" * 64
NEW_ARM64 = "b" * 64
NEW_COMMIT = "4" * 40
PNPM_VERSION = "12.29.0"
PNPM_SHA256 = "c" * 64


def write_file(root: Path, relative: str, content: str) -> Path:
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")
    return path


def pin_text(
    version: str = OLD_VERSION,
    amd64: str = OLD_AMD64,
    arm64: str = OLD_ARM64,
    commit: str = OLD_COMMIT,
) -> str:
    return (
        "# pin comment preserved by upgrades\n"
        f"BLOOD_VERSION={version}\n"
        f"BLOOD_SHA256_AMD64={amd64}\n"
        f"BLOOD_SHA256_ARM64={arm64}\n"
        f"BLOOD_COMMIT={commit}\n"
    )


def run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        text=True,
        capture_output=True,
        check=False,
    )


def node_toolchain_text(
    pnpm_version: str = PNPM_VERSION,
    pnpm_sha: str = PNPM_SHA256,
) -> str:
    return (
        "# node toolchain pin\n"
        "NODE_VERSION=26.15.1\n"
        "NODE_SHA256_AMD64=" + "d" * 64 + "\n"
        "NODE_SHA256_ARM64=" + "e" * 64 + "\n"
        f"PNPM_VERSION={pnpm_version}\n"
        f"PNPM_SHA256={pnpm_sha}\n"
    )


def make_check_fixture(root: Path) -> None:
    write_file(root, "tools/blood/toolchain.env", pin_text())
    write_file(root, "tools/node-toolchain.env", node_toolchain_text())
    write_file(
        root,
        "workspace.blood",
        f'Workspace {{\n    toolchain: "{OLD_VERSION}"\n    members: []\n}}\n',
    )
    write_file(
        root,
        "package.json",
        '{\n  "name": "zerodeck",\n  "private": true,\n  "packageManager": "pnpm@12.29.0"\n}\n',
    )
    write_file(
        root,
        "Dockerfile",
        "FROM ubuntu:26.04 AS blood\n"
        "ARG PNPM_VERSION=12.29.0\n"
        f"ARG PNPM_SHA256={PNPM_SHA256}\n"
        "COPY tools/blood/toolchain.env /tmp/blood-toolchain.env\n"
        "RUN set -eu; . /tmp/blood-toolchain.env; echo ${BLOOD_VERSION}\n"
        "RUN tarball=/tmp/pnpm-${PNPM_VERSION}.tgz; "
        'echo "${PNPM_SHA256}  ${tarball}" | sha256sum -c -; '
        'npm install --global "${tarball}"\n',
    )
    write_file(
        root,
        "tools/blood/Dockerfile",
        "FROM ubuntu:26.04\n"
        "COPY toolchain.env /tmp/blood-toolchain.env\n"
        "RUN set -eu; . /tmp/blood-toolchain.env; echo ${BLOOD_VERSION}\n",
    )
    write_file(
        root,
        "justfile",
        "blood_version := `sed -n 's/^BLOOD_VERSION=//p' tools/blood/toolchain.env | head -n1`\n"
        'blood_image := env("ZERODECK_BLOOD_IMAGE", "zerodeck-blood-dev:" + blood_version)\n',
    )
    write_file(
        root,
        "scripts/dev.sh",
        "#!/usr/bin/env bash\n"
        'PNPM_VERSION="12.29.0"\n'
        'PNPM_SHA256="__PNPM_SHA__"\n'
        'pnpm_tarball="pnpm-${PNPM_VERSION}.tgz"\n'
        'TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"\n'
        'BLOOD_VERSION="$(sed -n \'s/^BLOOD_VERSION=//p\' "${TOOLCHAIN_ENV}" | head -n 1)"\n'
        'BLOOD_IMAGE="${ZERODECK_BLOOD_IMAGE:-zerodeck-blood-dev:${BLOOD_VERSION}}"\n'.replace(
            "__PNPM_SHA__", PNPM_SHA256
        ),
    )
    write_file(
        root,
        ".github/actions/blood-image/action.yml",
        "runs:\n"
        "  using: composite\n"
        "  steps:\n"
        "    - name: Read Blood toolchain pin\n"
        "      id: pin\n"
        "      shell: bash\n"
        "      run: |\n"
        "        version=\"$(sed -n 's/^BLOOD_VERSION=//p' tools/blood/toolchain.env | head -n 1)\"\n"
        "        echo \"version=${version}\" >>\"${GITHUB_OUTPUT}\"\n"
        "    - name: Build\n"
        "      with:\n"
        "        tags: zerodeck-blood-dev:${{ steps.pin.outputs.version }}\n",
    )


def make_upgrade_fixture(root: Path) -> Path:
    write_file(root, "tools/blood/toolchain.env", pin_text())
    write_file(
        root,
        "workspace.blood",
        f'Workspace {{\n    toolchain: "{OLD_VERSION}"\n    members: []\n}}\n',
    )
    write_file(
        root,
        "README.md",
        f"# ZeroDeck\nBuilt with Blood {OLD_VERSION}; v{OLD_VERSION}; "
        f"pin {OLD_VERSION}; not 10.0.25 or 0.0.250.\n",
    )
    write_file(root, "AGENTS.md", f"Blood {OLD_VERSION} guide.\n")
    write_file(root, "CONTRIBUTING.md", f"Blood {OLD_VERSION} contributing.\n")
    write_file(root, "bench/README.md", f"Blood {OLD_VERSION} bench.\n")
    write_file(
        root,
        "docs/guides/dev.md",
        f"Image zerodeck-blood-dev:{OLD_VERSION} on host Blood {OLD_VERSION}.\n",
    )
    write_file(
        root,
        "docs/guides/checksums.md",
        f"SHA-256: `{OLD_AMD64}` and `{OLD_ARM64}`.\n",
    )
    write_file(
        root,
        "docs/architecture/performance-budget.md",
        f"Measured on Blood {OLD_VERSION} with digest {OLD_AMD64}.\n",
    )
    write_file(
        root,
        "tools/blood/README.md",
        f"Pin {OLD_VERSION}.\nSHA-256: `{OLD_AMD64}` and `{OLD_ARM64}`.\n",
    )
    write_file(root, "frontend/src/protocol/README.md", f"Host Blood {OLD_VERSION}.\n")
    write_file(root, "website/src/pages/index.astro", f"const v = 'Blood {OLD_VERSION}';\n")
    write_file(root, "website/src/lib/note.ts", f"// Blood {OLD_VERSION}\n")
    write_file(root, "website/src/lib/image.ts", f"export const tag = 'zerodeck-blood-dev:{OLD_VERSION}';\n")
    write_file(
        root,
        ".github/actions/blood-image/action.yml",
        f"# tag zerodeck-blood-dev:{OLD_VERSION}\n",
    )
    write_file(root, ".github/workflows/ci.yml", f"# Blood {OLD_VERSION}\n")
    write_file(root, ".github/ISSUE_TEMPLATE/bug.yml", f"description: Blood {OLD_VERSION}\n")
    write_file(
        root,
        "Dockerfile",
        f"# Blood {OLD_VERSION} comment\nRUN echo {OLD_VERSION}\n",
    )

    write_file(root, "apps/policy/graph_tests.blood", f'toolchain: "{OLD_VERSION}"\n')
    write_file(root, "apps/policy/policy_tests.blood", f"refs/tags/v{OLD_VERSION}\n")
    write_file(root, "bench/tests/report_tests.blood", f"blood {OLD_VERSION}\n")
    write_file(root, "packages/runtime/replay/dedup_key.blood", f"Blood {OLD_VERSION}\n")
    write_file(root, "tools/test-blood-pin.py", f'# Blood {OLD_VERSION}\n')
    write_file(root, "tools/test-fuzz-check.py", f'# Blood {OLD_VERSION}\n')
    write_file(root, "tools/test-test-harness.py", f'# Blood {OLD_VERSION}\n')
    write_file(root, "notes/audit.md", f"Blood {OLD_VERSION}\n")
    write_file(root, "package.lock", f'ref: "refs/tags/v{OLD_VERSION}"\n')

    sums = root / "SHA256SUMS.new.txt"
    sums.write_text(
        f"{NEW_AMD64}  blood-{NEW_VERSION}-linux-x86_64.tar.gz\n"
        f"{NEW_ARM64}  blood-{NEW_VERSION}-linux-aarch64.tar.gz\n",
        encoding="utf-8",
    )
    return sums


def make_license_fixture(root: Path, lock_hash: str | None = None) -> None:
    recorded_hash = "blake3:" + ("0" * 64)
    mismatch_hash = lock_hash or recorded_hash
    write_file(
        root,
        "package.lock",
        "Lock {\n  deps: [\n"
        "    LockedDep {\n"
        '      name: "html"\n'
        '      url: "https://github.com/anomalyco/blood.git"\n'
        '      version: "0.1.0"\n'
        f'      commit: "{NEW_COMMIT}"\n'
        f'      hash: "{mismatch_hash}"\n'
        '      path: "pkg/html"\n'
        "    }\n"
        "    LockedDep {\n"
        '      name: "http"\n'
        '      url: "https://github.com/anomalyco/blood.git"\n'
        '      version: "0.1.0"\n'
        f'      commit: "{NEW_COMMIT}"\n'
        f'      hash: "{recorded_hash}"\n'
        '      path: "pkg/http"\n'
        "    }\n"
        "    LockedDep {\n"
        '      name: "other"\n'
        '      url: "https://example.invalid/other.git"\n'
        '      version: "1.0.0"\n'
        f'      commit: "{OLD_COMMIT}"\n'
        f'      hash: "{recorded_hash}"\n'
        '      path: "pkg/other"\n'
        "    }\n"
        "  ]\n}\n",
    )
    licenses = {
        "schema": 1,
        "license_source": (
            "Upstream package metadata from the pinned Blood repository "
            f"(https://github.com/anomalyco/blood.git, MIT) at commit {OLD_COMMIT}; "
            "sidecar records reviewed licenses."
        ),
        "packages": {
            "html": {
                "version": "0.1.0",
                "url": "https://github.com/anomalyco/blood.git",
                "commit": OLD_COMMIT,
                "hash": recorded_hash,
                "path": "pkg/html",
                "license": "MIT",
            },
            "http": {
                "version": "0.1.0",
                "url": "https://github.com/anomalyco/blood.git",
                "commit": OLD_COMMIT,
                "hash": recorded_hash,
                "path": "pkg/http",
                "license": "MIT",
            },
            "other": {
                "version": "1.0.0",
                "url": "https://example.invalid/other.git",
                "commit": OLD_COMMIT,
                "hash": recorded_hash,
                "path": "pkg/other",
                "license": "MIT",
            },
        },
    }
    write_file(root, "package-licenses.json", json.dumps(licenses, indent=2) + "\n")


class PinParsingTests(unittest.TestCase):
    def test_valid_pin_parses_and_validates(self) -> None:
        values, errors = blood_pin.parse_pin_text(pin_text())
        self.assertEqual(errors, [])
        self.assertEqual(blood_pin.validate_pin_values(values), [])
        self.assertEqual(values["BLOOD_VERSION"], OLD_VERSION)

    def test_missing_unknown_duplicate_and_malformed_keys_fail(self) -> None:
        _values, errors = blood_pin.parse_pin_text(
            "# comment\n"
            f"BLOOD_VERSION={OLD_VERSION}\n"
            f"BLOOD_VERSION={OLD_VERSION}\n"
            f"BLOOD_SHA256_AMD64={OLD_AMD64}\n"
            "BLOOD_UNKNOWN=value\n"
            "not an assignment\n"
        )
        joined = "\n".join(errors)
        self.assertIn("missing pin key BLOOD_SHA256_ARM64", joined)
        self.assertIn("missing pin key BLOOD_COMMIT", joined)
        self.assertIn("duplicate pin key BLOOD_VERSION", joined)
        self.assertIn("unknown pin key 'BLOOD_UNKNOWN'", joined)
        self.assertIn("expected KEY=VALUE", joined)

    def test_invalid_values_fail(self) -> None:
        for bad_version in ("0.0", "00.0.25", "0.0.25.1", "v0.0.25", "0.0.25-01"):
            with self.subTest(version=bad_version):
                values = {
                    "BLOOD_VERSION": bad_version,
                    "BLOOD_SHA256_AMD64": OLD_AMD64,
                    "BLOOD_SHA256_ARM64": OLD_ARM64,
                    "BLOOD_COMMIT": OLD_COMMIT,
                }
                errors = blood_pin.validate_pin_values(values)
                self.assertTrue(any("BLOOD_VERSION" in error for error in errors))
        values = {
            "BLOOD_VERSION": OLD_VERSION,
            "BLOOD_SHA256_AMD64": "short",
            "BLOOD_SHA256_ARM64": "z" * 64,
            "BLOOD_COMMIT": "1234",
        }
        errors = "\n".join(blood_pin.validate_pin_values(values))
        self.assertIn("BLOOD_SHA256_AMD64", errors)
        self.assertIn("BLOOD_SHA256_ARM64", errors)
        self.assertIn("BLOOD_COMMIT", errors)

    def test_semver_ordering(self) -> None:
        key = blood_pin.parse_semver
        self.assertGreater(key("0.0.26"), key("0.0.25"))
        self.assertGreater(key("0.1.0"), key("0.0.99"))
        self.assertLess(key("0.0.26-rc.1"), key("0.0.26"))
        self.assertEqual(key("0.0.26+build.1"), key("0.0.26+build.2"))
        self.assertIsNone(key("0.0"))


class ShowTests(unittest.TestCase):
    def test_show_fields(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_check_fixture(root)
            result = run_cli("show", "--repo-root", str(root))
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(f"version={OLD_VERSION}", result.stdout)
            self.assertIn(f"image=zerodeck-blood-dev:{OLD_VERSION}", result.stdout)
            version = run_cli("show", "version", "--repo-root", str(root))
            self.assertEqual(version.stdout.strip(), OLD_VERSION)
            image = run_cli("show", "image", "--repo-root", str(root))
            self.assertEqual(image.stdout.strip(), f"zerodeck-blood-dev:{OLD_VERSION}")
            commit = run_cli("show", "commit", "--repo-root", str(root))
            self.assertEqual(commit.stdout.strip(), OLD_COMMIT)


class CheckTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        make_check_fixture(self.root)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def assert_fails(self, *needles: str) -> subprocess.CompletedProcess[str]:
        result = run_cli("check", "--repo-root", str(self.root))
        self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
        combined = result.stdout + result.stderr
        self.assertIn("error:", combined)
        for needle in needles:
            self.assertIn(needle, combined)
        return result

    def test_valid_fixture_passes(self) -> None:
        result = run_cli("check", "--repo-root", str(self.root))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("blood-pin: ok", result.stdout)

    def test_workspace_mismatch_fails(self) -> None:
        write_file(
            self.root,
            "workspace.blood",
            'Workspace {\n    toolchain: "0.0.24"\n    members: []\n}\n',
        )
        self.assert_fails("workspace.blood toolchain")

    def test_reintroduced_arg_fails(self) -> None:
        with (self.root / "Dockerfile").open("a", encoding="utf-8") as handle:
            handle.write(f"ARG BLOOD_VERSION={OLD_VERSION}\n")
        self.assert_fails("ARG BLOOD_VERSION")

    def test_reintroduced_sha_arg_in_blood_dockerfile_fails(self) -> None:
        with (self.root / "tools/blood/Dockerfile").open("a", encoding="utf-8") as handle:
            handle.write(f"ARG BLOOD_SHA256_AMD64={OLD_AMD64}\n")
        self.assert_fails("tools/blood/Dockerfile", "ARG BLOOD_SHA256_AMD64")

    def test_literal_tags_fail_in_each_consumer(self) -> None:
        for rel in (
            "justfile",
            "scripts/dev.sh",
            ".github/actions/blood-image/action.yml",
        ):
            for version in (OLD_VERSION, "1.0.0"):
                with self.subTest(file=rel, version=version):
                    path = self.root / rel
                    original = path.read_text(encoding="utf-8")
                    path.write_text(
                        original + f"# zerodeck-blood-dev:{version}\n",
                        encoding="utf-8",
                    )
                    try:
                        self.assert_fails(rel, "hardcoded")
                    finally:
                        path.write_text(original, encoding="utf-8")

    def test_dev_script_without_pin_reference_fails(self) -> None:
        write_file(self.root, "scripts/dev.sh", "#!/usr/bin/env bash\necho dev\n")
        self.assert_fails("scripts/dev.sh", "tools/blood/toolchain.env")

    def test_dockerfile_without_pin_reference_fails(self) -> None:
        write_file(self.root, "Dockerfile", "FROM ubuntu:26.04 AS blood\nRUN true\n")
        self.assert_fails("Dockerfile", "COPY tools/blood/toolchain.env", "must source")

    def test_blood_dockerfile_without_pin_reference_fails(self) -> None:
        write_file(self.root, "tools/blood/Dockerfile", "FROM ubuntu:26.04\nRUN true\n")
        self.assert_fails("tools/blood/Dockerfile", "COPY toolchain.env", "must source")

    def test_dockerfile_comment_only_pin_reference_fails(self) -> None:
        write_file(
            self.root,
            "Dockerfile",
            "FROM ubuntu:26.04 AS blood\n"
            "# COPY tools/blood/toolchain.env /tmp/blood-toolchain.env\n"
            "# RUN . /tmp/blood-toolchain.env\n"
            "RUN true\n",
        )
        self.assert_fails("Dockerfile", "COPY tools/blood/toolchain.env", "must source")

    def test_dockerfile_copy_without_source_line_fails(self) -> None:
        write_file(
            self.root,
            "tools/blood/Dockerfile",
            "FROM ubuntu:26.04\n"
            "COPY toolchain.env /tmp/blood-toolchain.env\n"
            "RUN true\n",
        )
        self.assert_fails("tools/blood/Dockerfile", "must source")

    def test_dockerfile_source_without_copy_line_fails(self) -> None:
        write_file(
            self.root,
            "Dockerfile",
            "FROM ubuntu:26.04 AS blood\n"
            "RUN set -eu; . /tmp/blood-toolchain.env; true\n",
        )
        self.assert_fails("Dockerfile", "COPY tools/blood/toolchain.env")

    def test_justfile_without_pin_reference_fails(self) -> None:
        write_file(self.root, "justfile", 'blood_image := "zerodeck-blood-dev:local"\n')
        self.assert_fails("justfile", "tools/blood/toolchain.env")

    def test_justfile_comment_pin_reference_fails(self) -> None:
        write_file(
            self.root,
            "justfile",
            "# tools/blood/toolchain.env\n"
            'blood_image := "zerodeck-blood-dev:local"\n',
        )
        self.assert_fails("justfile", "tools/blood/toolchain.env")

    def test_action_without_pin_output_fails(self) -> None:
        action = self.root / ".github/actions/blood-image/action.yml"
        text = action.read_text(encoding="utf-8")
        action.write_text(text.replace("steps.pin.outputs.version", "steps.other.outputs.version"))
        self.assert_fails("steps.pin.outputs.version")

    def test_dockerfile_pnpm_drift_fails(self) -> None:
        dockerfile = self.root / "Dockerfile"
        text = dockerfile.read_text(encoding="utf-8")
        dockerfile.write_text(text.replace("ARG PNPM_VERSION=12.29.0", "ARG PNPM_VERSION=12.28.0"))
        self.assert_fails("Dockerfile PNPM_VERSION", "does not match package.json")

    def test_dockerfile_pnpm_sha_drift_fails(self) -> None:
        dockerfile = self.root / "Dockerfile"
        text = dockerfile.read_text(encoding="utf-8")
        dockerfile.write_text(
            text.replace(
                f"ARG PNPM_SHA256={PNPM_SHA256}",
                f"ARG PNPM_SHA256={'d' * 64}",
            )
        )
        self.assert_fails("Dockerfile PNPM_SHA256", "does not match tools/node-toolchain.env")

    def test_dockerfile_missing_pnpm_sha_arg_fails(self) -> None:
        dockerfile = self.root / "Dockerfile"
        text = dockerfile.read_text(encoding="utf-8")
        dockerfile.write_text(text.replace(f"ARG PNPM_SHA256={PNPM_SHA256}\n", ""))
        self.assert_fails("Dockerfile must declare ARG PNPM_SHA256")

    def test_dockerfile_missing_pnpm_tarball_download_fails(self) -> None:
        dockerfile = self.root / "Dockerfile"
        text = dockerfile.read_text(encoding="utf-8")
        dockerfile.write_text(text.replace("pnpm-${PNPM_VERSION}.tgz", "pnpm.tgz"))
        self.assert_fails("Dockerfile must download the pinned pnpm-${PNPM_VERSION}.tgz tarball")

    def test_dockerfile_missing_pnpm_checksum_fails(self) -> None:
        dockerfile = self.root / "Dockerfile"
        text = dockerfile.read_text(encoding="utf-8")
        dockerfile.write_text(text.replace("sha256sum -c -", "true"))
        self.assert_fails("Dockerfile must verify the pnpm tarball")

    def test_dockerfile_npm_registry_pnpm_install_fails(self) -> None:
        dockerfile = self.root / "Dockerfile"
        with dockerfile.open("a", encoding="utf-8") as handle:
            handle.write('RUN npm install --global "pnpm@${PNPM_VERSION}"\n')
        self.assert_fails("Dockerfile must install pnpm from the verified tarball")

    def test_dev_script_pnpm_drift_fails(self) -> None:
        script = self.root / "scripts/dev.sh"
        text = script.read_text(encoding="utf-8")
        script.write_text(text.replace('PNPM_VERSION="12.29.0"', 'PNPM_VERSION="12.28.0"'))
        self.assert_fails("scripts/dev.sh PNPM_VERSION", "does not match package.json")

    def test_dev_script_reading_package_json_passes(self) -> None:
        script = self.root / "scripts/dev.sh"
        script.write_text(
            "#!/usr/bin/env bash\n"
            'PNPM_VERSION=""\n'
            'PNPM_VERSION="$(sed -n \'s/.*"packageManager".*"pnpm@\\([^"]*\\)".*/\\1/p\' package.json)"\n'
            f'PNPM_SHA256="{PNPM_SHA256}"\n'
            'pnpm_tarball="pnpm-${PNPM_VERSION}.tgz"\n'
            'TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"\n'
            'BLOOD_VERSION="$(sed -n \'s/^BLOOD_VERSION=//p\' "${TOOLCHAIN_ENV}" | head -n 1)"\n',
            encoding="utf-8",
        )
        result = run_cli("check", "--repo-root", str(self.root))
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_dev_script_without_pnpm_pin_check_fails(self) -> None:
        script = self.root / "scripts/dev.sh"
        script.write_text(
            "#!/usr/bin/env bash\n"
            'PNPM_VERSION="12.29.0"\n'
            'TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"\n'
            'BLOOD_VERSION="$(sed -n \'s/^BLOOD_VERSION=//p\' "${TOOLCHAIN_ENV}" | head -n 1)"\n',
            encoding="utf-8",
        )
        self.assert_fails("scripts/dev.sh must verify the pnpm tarball against PNPM_SHA256")

    def test_dev_script_without_pnpm_tarball_download_fails(self) -> None:
        script = self.root / "scripts/dev.sh"
        script.write_text(
            "#!/usr/bin/env bash\n"
            'PNPM_VERSION="12.29.0"\n'
            f'PNPM_SHA256="{PNPM_SHA256}"\n'
            'TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"\n'
            'BLOOD_VERSION="$(sed -n \'s/^BLOOD_VERSION=//p\' "${TOOLCHAIN_ENV}" | head -n 1)"\n',
            encoding="utf-8",
        )
        self.assert_fails("scripts/dev.sh must download the pinned pnpm-<version>.tgz tarball")

    def test_dev_script_lib_module_pnpm_drift_fails(self) -> None:
        write_file(
            self.root,
            "scripts/lib/dev-bootstrap.sh",
            '#!/usr/bin/env bash\nPNPM_VERSION="12.28.0"\n',
        )
        self.assert_fails("scripts/dev.sh PNPM_VERSION", "12.28.0")

    def test_dev_script_lib_module_pnpm_tarball_split_passes_and_fails_closed(self) -> None:
        script = self.root / "scripts/dev.sh"
        script.write_text(
            "#!/usr/bin/env bash\n"
            'PNPM_VERSION=""\n'
            'PNPM_VERSION="$(sed -n \'s/.*"packageManager".*"pnpm@\\([^"]*\\)".*/\\1/p\' package.json)"\n'
            'TOOLCHAIN_ENV="${ROOT}/tools/blood/toolchain.env"\n'
            'BLOOD_VERSION="$(sed -n \'s/^BLOOD_VERSION=//p\' "${TOOLCHAIN_ENV}" | head -n 1)"\n',
            encoding="utf-8",
        )
        module = write_file(
            self.root,
            "scripts/lib/dev-bootstrap.sh",
            "#!/usr/bin/env bash\n"
            f'PNPM_SHA256="{PNPM_SHA256}"\n'
            'pnpm_tarball="${CACHE_HOST}/downloads/pnpm-${PNPM_VERSION}.tgz"\n',
        )
        result = run_cli("check", "--repo-root", str(self.root))
        self.assertEqual(result.returncode, 0, result.stderr)
        module.write_text("#!/usr/bin/env bash\n# removed\n", encoding="utf-8")
        self.assert_fails("scripts/dev.sh must verify the pnpm tarball against PNPM_SHA256")
        module.write_text(
            "#!/usr/bin/env bash\n"
            f'PNPM_SHA256="{PNPM_SHA256}"\n',
            encoding="utf-8",
        )
        self.assert_fails("scripts/dev.sh must download the pinned pnpm-<version>.tgz tarball")

    def test_dev_script_lib_module_literal_tag_fails(self) -> None:
        write_file(
            self.root,
            "scripts/lib/dev-runtime.sh",
            "#!/usr/bin/env bash\n# zerodeck-blood-dev:0.0.25\n",
        )
        self.assert_fails("scripts/lib/dev-runtime.sh", "hardcoded")

    def test_node_toolchain_invalid_or_missing_pnpm_pin_fails(self) -> None:
        write_file(
            self.root,
            "tools/node-toolchain.env",
            node_toolchain_text(pnpm_sha="not-a-digest"),
        )
        self.assert_fails("PNPM_SHA256", "64 hex")

        write_file(
            self.root,
            "tools/node-toolchain.env",
            "NODE_VERSION=26.15.1\n"
            f"NODE_SHA256_AMD64={'d' * 64}\n"
            f"NODE_SHA256_ARM64={'e' * 64}\n",
        )
        self.assert_fails("missing pin key PNPM_VERSION", "missing pin key PNPM_SHA256")

    def test_node_toolchain_pnpm_version_drift_fails(self) -> None:
        write_file(
            self.root,
            "tools/node-toolchain.env",
            node_toolchain_text(pnpm_version="12.28.0"),
        )
        self.assert_fails(
            "tools/node-toolchain.env PNPM_VERSION",
            "does not match package.json pnpm@12.29.0",
        )

    def test_missing_node_toolchain_env_fails(self) -> None:
        (self.root / "tools/node-toolchain.env").unlink()
        self.assert_fails("missing pin file tools/node-toolchain.env")

    def test_missing_pnpm_declarations_fail(self) -> None:
        (self.root / "package.json").write_text('{"name": "zerodeck"}\n', encoding="utf-8")
        self.assert_fails("package.json", "packageManager pnpm@")

    def test_invalid_pin_values_fail(self) -> None:
        write_file(self.root, "tools/blood/toolchain.env", pin_text(amd64="abc"))
        self.assert_fails("BLOOD_SHA256_AMD64", "64 hex")

    def test_missing_pin_file_fails(self) -> None:
        (self.root / "tools/blood/toolchain.env").unlink()
        self.assert_fails("missing pin file")


class UpgradeTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        self.sums = make_upgrade_fixture(self.root)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def snapshot(self) -> dict[str, bytes]:
        return {
            path.relative_to(self.root).as_posix(): path.read_bytes()
            for path in sorted(self.root.rglob("*"))
            if path.is_file()
        }

    def test_upgrade_rewrites_pin_workspace_and_allowlist_only(self) -> None:
        deny_rels = [
            "apps/policy/graph_tests.blood",
            "apps/policy/policy_tests.blood",
            "bench/tests/report_tests.blood",
            "packages/runtime/replay/dedup_key.blood",
            "tools/test-blood-pin.py",
            "tools/test-fuzz-check.py",
            "tools/test-test-harness.py",
            "notes/audit.md",
        ]
        before_deny = {rel: (self.root / rel).read_bytes() for rel in deny_rels}
        before_lock = (self.root / "package.lock").read_bytes()
        before_performance = (
            self.root / "docs/architecture/performance-budget.md"
        ).read_bytes()

        result = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sums-file",
            str(self.sums),
            "--commit",
            NEW_COMMIT,
            "--repo-root",
            str(self.root),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        pin = (self.root / "tools/blood/toolchain.env").read_text(encoding="utf-8")
        self.assertIn("# pin comment preserved by upgrades", pin)
        self.assertIn(f"BLOOD_VERSION={NEW_VERSION}", pin)
        self.assertIn(f"BLOOD_SHA256_AMD64={NEW_AMD64}", pin)
        self.assertIn(f"BLOOD_SHA256_ARM64={NEW_ARM64}", pin)
        self.assertIn(f"BLOOD_COMMIT={NEW_COMMIT}", pin)
        self.assertNotIn(OLD_VERSION, pin)

        workspace = (self.root / "workspace.blood").read_text(encoding="utf-8")
        self.assertIn(f'toolchain: "{NEW_VERSION}"', workspace)

        readme = (self.root / "README.md").read_text(encoding="utf-8")
        self.assertIn(f"Blood {NEW_VERSION}", readme)
        self.assertIn(f"v{NEW_VERSION}", readme)
        self.assertIn("10.0.25", readme)
        self.assertIn("0.0.250", readme)
        self.assertIn("README.md (3 replacements)", result.stdout)

        for rel in (
            "AGENTS.md",
            "CONTRIBUTING.md",
            "bench/README.md",
            "docs/guides/dev.md",
            "tools/blood/README.md",
            "frontend/src/protocol/README.md",
            "website/src/pages/index.astro",
            "website/src/lib/note.ts",
            "website/src/lib/image.ts",
            ".github/actions/blood-image/action.yml",
            ".github/workflows/ci.yml",
            ".github/ISSUE_TEMPLATE/bug.yml",
        ):
            with self.subTest(rel=rel):
                text = (self.root / rel).read_text(encoding="utf-8")
                self.assertIn(NEW_VERSION, text)
                self.assertNotIn(OLD_VERSION, text)

        for rel in ("docs/guides/checksums.md", "tools/blood/README.md"):
            with self.subTest(rel=rel):
                text = (self.root / rel).read_text(encoding="utf-8")
                self.assertIn(NEW_AMD64, text)
                self.assertIn(NEW_ARM64, text)
                self.assertNotIn(OLD_AMD64, text)
                self.assertNotIn(OLD_ARM64, text)
        self.assertIn("tools/blood/README.md (3 replacements)", result.stdout)
        self.assertIn("docs/guides/checksums.md (2 replacements)", result.stdout)

        self.assertEqual(
            (self.root / "docs/architecture/performance-budget.md").read_bytes(),
            before_performance,
        )
        self.assertIn("docs/architecture/performance-budget.md", result.stdout)

        dockerfile = (self.root / "Dockerfile").read_text(encoding="utf-8")
        self.assertIn(f"# Blood {NEW_VERSION} comment", dockerfile)
        self.assertIn(f"RUN echo {OLD_VERSION}", dockerfile)

        for rel in deny_rels:
            self.assertEqual((self.root / rel).read_bytes(), before_deny[rel], rel)
        self.assertEqual((self.root / "package.lock").read_bytes(), before_lock)

        self.assertIn("review these leftovers", result.stdout)
        self.assertIn("package.lock", result.stdout)
        self.assertIn("Dockerfile", result.stdout)
        for step in (
            "just setup",
            "blood pkg update",
            "sync-licenses",
            "just check-blood",
            "just check-policy",
            "just lint-infra",
            "website/scripts/generate-badge.mjs",
        ):
            self.assertIn(step, result.stdout)

    def test_performance_budget_is_left_untouched_and_reported(self) -> None:
        path = self.root / "docs/architecture/performance-budget.md"
        before = path.read_bytes()
        result = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sums-file",
            str(self.sums),
            "--commit",
            NEW_COMMIT,
            "--repo-root",
            str(self.root),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(path.read_bytes(), before)
        self.assertIn("docs/architecture/performance-budget.md", result.stdout)

    def test_dry_run_changes_nothing_and_prints_plan(self) -> None:
        before = self.snapshot()
        result = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sums-file",
            str(self.sums),
            "--commit",
            NEW_COMMIT,
            "--dry-run",
            "--repo-root",
            str(self.root),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.snapshot(), before)
        self.assertIn("dry-run", result.stdout)
        self.assertIn("README.md (3 replacements)", result.stdout)
        self.assertIn("package.lock", result.stdout)
        self.assertNotIn("next steps:", result.stdout)

    def test_offline_upgrade_keeps_commit_when_unknown(self) -> None:
        result = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sums-file",
            str(self.sums),
            "--repo-root",
            str(self.root),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        pin = (self.root / "tools/blood/toolchain.env").read_text(encoding="utf-8")
        self.assertIn(f"BLOOD_COMMIT={OLD_COMMIT}", pin)
        self.assertIn(f"BLOOD_VERSION={NEW_VERSION}", pin)
        combined = result.stdout + result.stderr
        self.assertIn("keeping BLOOD_COMMIT", combined)

    def test_explicit_hashes_work_without_network_or_sums_file(self) -> None:
        result = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sha256-amd64",
            NEW_AMD64,
            "--sha256-arm64",
            NEW_ARM64,
            "--commit",
            NEW_COMMIT,
            "--repo-root",
            str(self.root),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        pin = (self.root / "tools/blood/toolchain.env").read_text(encoding="utf-8")
        self.assertIn(f"BLOOD_SHA256_AMD64={NEW_AMD64}", pin)
        self.assertIn(f"BLOOD_SHA256_ARM64={NEW_ARM64}", pin)

    def test_semver_ordering_and_invalid_versions_rejected(self) -> None:
        before = self.snapshot()
        for version in ("0.0.25", "0.0.24", "0.0", "0.0.26.1", "v0.0.26", "00.0.26"):
            with self.subTest(version=version):
                result = run_cli(
                    "upgrade",
                    version,
                    "--sha256-amd64",
                    NEW_AMD64,
                    "--sha256-arm64",
                    NEW_ARM64,
                    "--commit",
                    NEW_COMMIT,
                    "--repo-root",
                    str(self.root),
                )
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn("error:", result.stderr)
                self.assertEqual(self.snapshot(), before)

    def test_invalid_sums_file_and_digests_fail(self) -> None:
        incomplete = self.root / "SHA256SUMS.incomplete.txt"
        incomplete.write_text(
            f"{NEW_AMD64}  blood-{NEW_VERSION}-linux-x86_64.tar.gz\n",
            encoding="utf-8",
        )
        result = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sums-file",
            str(incomplete),
            "--commit",
            NEW_COMMIT,
            "--repo-root",
            str(self.root),
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no digest", result.stderr)

        bad = run_cli(
            "upgrade",
            NEW_VERSION,
            "--sha256-amd64",
            "xyz",
            "--sha256-arm64",
            NEW_ARM64,
            "--commit",
            NEW_COMMIT,
            "--repo-root",
            str(self.root),
        )
        self.assertNotEqual(bad.returncode, 0)
        self.assertIn("--sha256-amd64", bad.stderr)


class SyncLicensesTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_sync_mirrors_commits_and_license_source(self) -> None:
        make_license_fixture(self.root)
        result = run_cli("sync-licenses", "--repo-root", str(self.root))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        licenses = json.loads((self.root / "package-licenses.json").read_text(encoding="utf-8"))
        self.assertEqual(licenses["packages"]["html"]["commit"], NEW_COMMIT)
        self.assertEqual(licenses["packages"]["http"]["commit"], NEW_COMMIT)
        self.assertEqual(licenses["packages"]["other"]["commit"], OLD_COMMIT)
        self.assertIn(f"at commit {NEW_COMMIT}", licenses["license_source"])
        self.assertNotIn(OLD_COMMIT, licenses["license_source"])
        self.assertTrue((self.root / "package-licenses.json").read_text().endswith("\n"))

    def test_hash_mismatch_fails_closed_unless_forced(self) -> None:
        new_hash = "blake3:" + ("f" * 64)
        make_license_fixture(self.root, lock_hash=new_hash)
        before = (self.root / "package-licenses.json").read_bytes()
        result = run_cli("sync-licenses", "--repo-root", str(self.root))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("html", result.stderr)
        self.assertIn("blake3", result.stderr)
        self.assertEqual((self.root / "package-licenses.json").read_bytes(), before)

        forced = run_cli("sync-licenses", "--force-hashes", "--repo-root", str(self.root))
        self.assertEqual(forced.returncode, 0, forced.stdout + forced.stderr)
        licenses = json.loads((self.root / "package-licenses.json").read_text(encoding="utf-8"))
        self.assertEqual(licenses["packages"]["html"]["hash"], new_hash)
        self.assertEqual(licenses["packages"]["html"]["commit"], NEW_COMMIT)
        self.assertIn(f"at commit {NEW_COMMIT}", licenses["license_source"])


if __name__ == "__main__":
    unittest.main()
