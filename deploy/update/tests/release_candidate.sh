#!/usr/bin/env bash
# Validate the release.py candidate decision used by release-pipeline.yml: build, reuse, qualify,
# fail on integrity mismatch, and never rebuild a partial candidate.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-candidate.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT
root="${tmp}/root"
state="${tmp}/state.json"
gh="${tmp}/gh"
mkdir -p "${root}/deploy/update" "${tmp}/files"
cat >"${root}/deploy/update/provenance.sh" <<'SH'
#!/usr/bin/env bash
if [[ "$*" == *verify-build* ]]; then
    exit 0
fi
exit "${FAKE_QUALIFICATION_RESULT:-0}"
SH
chmod 0755 "${root}/deploy/update/provenance.sh"

cat >"${gh}" <<'PY'
#!/usr/bin/env python3
import json
import os
import sys

state_path = os.environ["FAKE_STATE"]
state = json.load(open(state_path, encoding="utf-8"))
args = sys.argv[1:]
if args[:1] != ["api"]:
    raise SystemExit(f"unexpected gh call: {args}")
url = args[1]
if url == "repos/fixture/repo/releases/42":
    print(json.dumps(state["release"]))
    raise SystemExit(0)
if url.startswith("repos/fixture/repo/releases/assets/"):
    asset_id = url.rsplit("/", 1)[-1]
    path = state["files"].get(asset_id)
    if not path:
        raise SystemExit(1)
    sys.stdout.buffer.write(open(path, "rb").read())
    raise SystemExit(0)
if url == "repos/fixture/repo/releases?per_page=100":
    print(json.dumps([state["release"]]))
    raise SystemExit(0)
raise SystemExit(f"unexpected gh url: {url}")
PY
chmod 0755 "${gh}"
export FAKE_STATE="${state}"

source_sha="$(printf 'a%.0s' {1..40})"
release_id=42
write_state() {
    local mode="$1"
    python3 - "${state}" "${tmp}/files" "${source_sha}" "${mode}" <<'PY'
import hashlib
import json
import sys
from pathlib import Path

state_path, files, source, mode = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4]
for entry in files.iterdir():
    entry.unlink()
release = {
    "id": 42,
    "tag_name": "v0.1.8",
    "draft": True,
    "prerelease": False,
    "immutable": False,
    "target_commitish": source,
    "assets": [],
}
if mode == "empty":
    json.dump({"release": release, "files": {}}, open(state_path, "w"))
    raise SystemExit(0)
if mode == "partial":
    path = files / "managed"
    path.write_bytes(b"partial managed bytes\n")
    release["assets"] = [{"id": 1, "name": "zerodeck-v0.1.8-linux-x86_64.managed.tar.gz", "size": path.stat().st_size}]
    json.dump({"release": release, "files": {"1": str(path)}}, open(state_path, "w"))
    raise SystemExit(0)

tag = "v0.1.8"
names = [
    f"zerodeck-{tag}-linux-x86_64.tar.gz",
    f"zerodeck-{tag}-linux-x86_64.managed.tar.gz",
    "SHA256SUMS.txt",
    "install.sh",
    "install.sh.sha256",
    "ZeroDeck-Install.desktop",
    "zerodeck-install-linux-x86_64",
]
contents = {name: f"{name} fixture\n".encode() for name in names}
assets = {}
release["assets"] = []
for index, name in enumerate(["candidate.json", *names], start=1):
    path = files / name
    path.write_bytes(contents.get(name, b""))
    release["assets"].append({"id": index, "name": name, "size": path.stat().st_size})
    if name != "candidate.json":
        assets[name] = {
            "sha256": hashlib.sha256(contents[name]).hexdigest(),
            "size": len(contents[name]),
        }
manifest = {
    "schema": 1,
    "tag": tag,
    "version": "0.1.8",
    "channel": "stable",
    "releaseId": 42,
    "sourceSha": source,
    "releaseSha": source,
    "buildId": f"{tag}-{source}",
    "imageDigest": "sha256:" + "b" * 64,
    "qualificationProfile": "full",
    "assets": assets,
}
(files / "candidate.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
files_map = {str(asset["id"]): str(files / asset["name"]) for asset in release["assets"]}
if mode == "mismatch":
    managed = files / f"zerodeck-{tag}-linux-x86_64.managed.tar.gz"
    managed.write_bytes(b"x" * len(contents[managed.name]))
json.dump({"release": release, "files": files_map}, open(state_path, "w"))
PY
}

candidate() {
    local out="$1"
    shift
    python3 "${repo_root}/deploy/update/release.py" \
        --repo fixture/repo --root "${root}" --gh "${gh}" \
        candidate --verify --channel stable --tag v0.1.8 --release-id 42 \
        --source-sha "${source_sha}" --work-dir "${tmp}/work" --output "${out}" "$@"
}

assert_field() {
    python3 - "${1}" "$2" "$3" <<'PY'
import json
import sys

payload = json.load(open(sys.argv[1], encoding="utf-8"))
assert str(payload[sys.argv[2]]) == sys.argv[3], payload
PY
}

# 1. An empty draft needs a build.
write_state empty
candidate "${tmp}/empty.json" --operation release
assert_field "${tmp}/empty.json" needs_build 1
assert_field "${tmp}/empty.json" state draft

# 2. A valid attested candidate is reused.
write_state valid
candidate "${tmp}/valid.json" --operation release
assert_field "${tmp}/valid.json" needs_build 0
assert_field "${tmp}/valid.json" needs_qualify 0
assert_field "${tmp}/valid.json" managed_sha256 "$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "${tmp}/files/zerodeck-v0.1.8-linux-x86_64.managed.tar.gz")"

# 3. Missing qualification evidence makes prepare qualify, but Publish refuses.
FAKE_QUALIFICATION_RESULT=1 candidate "${tmp}/unqualified.json" --operation prepare
assert_field "${tmp}/unqualified.json" needs_qualify 1
if FAKE_QUALIFICATION_RESULT=1 candidate "${tmp}/publish-unqualified.json" --operation publish >"${tmp}/publish.log" 2>&1; then
    echo "error: publish accepted an unqualified candidate" >&2
    exit 1
fi
grep -q "run prepare first" "${tmp}/publish.log"

# 4. A digest mismatch fails before any build/reuse decision.
write_state mismatch
if candidate "${tmp}/mismatch.json" --operation release >"${tmp}/mismatch.log" 2>&1; then
    echo "error: a digest mismatch was accepted" >&2
    exit 1
fi
grep -q "does not match candidate.json" "${tmp}/mismatch.log"

# 5. A partial upload without candidate.json fails instead of rebuilding.
write_state partial
if candidate "${tmp}/partial.json" --operation release >"${tmp}/partial.log" 2>&1; then
    echo "error: a partial candidate was rebuilt" >&2
    exit 1
fi
grep -q "assets but no candidate.json" "${tmp}/partial.log"

echo "release candidate tests passed"
