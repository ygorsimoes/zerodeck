#!/usr/bin/env bash
# Release-ID publication, upload-host, failed-upload retry, concurrent-publish and immutable-release
# tests. The fake curl/gh pair models the real API split: JSON/release asset management on
# api.github.com and raw asset uploads on the release's uploads.github.com upload_url.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-publish-test.XXXXXX")"
trap 'if [[ "${ZERODECK_KEEP_TMP:-0}" == "1" ]]; then echo "kept test dir: ${tmp}" >&2; else rm -rf "${tmp}"; fi' EXIT

export FAKE_GH_STATE="${tmp}/gh-state"
export FAKE_GH_LOG="${tmp}/gh.log"
export FAKE_CURL_LOG="${tmp}/curl.log"
export GH_TOKEN="fixture-token"
mkdir -p "${FAKE_GH_STATE}/files"
: >"${FAKE_GH_LOG}"
: >"${FAKE_CURL_LOG}"

reset_release() {
    python3 - "${FAKE_GH_STATE}/release.json" "${FAKE_RELEASE_TAG:-v1.2.3}" <<'PY'
import json, sys
json.dump({
    "id": 42,
    "tag_name": sys.argv[2],
    "draft": True,
    "prerelease": False,
    "immutable": False,
    "upload_url": "https://uploads.github.com/repos/fixture/repo/releases/42/assets{?name,label}",
    "assets": [],
}, open(sys.argv[1], "w"))
PY
    rm -rf "${FAKE_GH_STATE}/files"
    mkdir -p "${FAKE_GH_STATE}/files"
    rm -f "${FAKE_GH_STATE}/failed-once" "${FAKE_GH_STATE}/uploaded-once"
    : >"${FAKE_GH_LOG}"
    : >"${FAKE_CURL_LOG}"
}
reset_release

fake_gh="${tmp}/gh"
cat >"${fake_gh}" <<'PY'
#!/usr/bin/env python3
import json
import os
import pathlib
import shutil
import sys

state = pathlib.Path(os.environ["FAKE_GH_STATE"])
log = pathlib.Path(os.environ["FAKE_GH_LOG"])
args = sys.argv[1:]
log.write_text(log.read_text() + " ".join(args) + "\n")

def fail(message=""):
    if message:
        print(message, file=sys.stderr)
    raise SystemExit(1)

def load():
    return json.load(open(state / "release.json", encoding="utf-8"))

def save(document):
    json.dump(document, open(state / "release.json", "w", encoding="utf-8"))

if not args or args[0] != "api":
    fail("unsupported gh command")
rest = args[1:]
method = "GET"
url = None
fields = {}
input_payload = None
index = 0
while index < len(rest):
    item = rest[index]
    if item == "--method":
        method = rest[index + 1]; index += 2
    elif item in ("-f", "--raw-field", "-F", "--field"):
        value = rest[index + 1]
        key, _, val = value.partition("=")
        fields[key] = val
        index += 2
    elif item == "-H":
        index += 2
    elif item == "--input":
        source = rest[index + 1]
        text = sys.stdin.read() if source == "-" else pathlib.Path(source).read_text(encoding="utf-8")
        input_payload = json.loads(text)
        index += 2
    elif item.startswith("-"):
        fail(f"unsupported flag {item}")
    else:
        url = item; index += 1
if url is None:
    fail("missing url")

document = load()

if url == "repos/fixture/repo/releases/42" and method == "GET":
    assets = []
    for asset in document["assets"]:
        path = state / "files" / str(asset["id"])
        assets.append({"id": asset["id"], "name": asset["name"], "size": path.stat().st_size})
    print(json.dumps({**document, "assets": assets}))
    raise SystemExit(0)

if url == "repos/fixture/repo/immutable-releases" and method == "GET":
    if os.environ.get("FAKE_IMMUTABLE_UNREADABLE") == "1":
        fail("HTTP 403: Resource not accessible by integration")
    if os.environ.get("FAKE_IMMUTABLE_DISABLED") == "1":
        # The real API reports a disabled policy as a successful response, not an error.
        print(json.dumps({"enabled": False, "enforced_by_owner": False}))
        raise SystemExit(0)
    print(json.dumps({"enabled": True, "enforced_by_owner": False}))
    raise SystemExit(0)

if url.startswith("repos/fixture/repo/releases/assets/") and method == "GET":
    asset_id = int(url.rsplit("/", 1)[1])
    path = state / "files" / str(asset_id)
    if not path.is_file():
        fail("asset file missing")
    sys.stdout.buffer.write(path.read_bytes())
    raise SystemExit(0)

if url.startswith("repos/fixture/repo/releases/assets/") and method == "DELETE":
    asset_id = int(url.rsplit("/", 1)[1])
    document["assets"] = [asset for asset in document["assets"] if asset["id"] != asset_id]
    save(document)
    (state / "files" / str(asset_id)).unlink(missing_ok=True)
    print("{}")
    raise SystemExit(0)

if "/releases/42/assets" in url and method == "POST":
    fail("asset upload must use the release upload_url on uploads.github.com")

if url == "repos/fixture/repo/releases/42" and method == "PATCH":
    payload = input_payload or {}
    if "body" in payload:
        # GitHub replaces a draft's tag with an untagged-* placeholder on any PATCH that does not
        # resend tag_name. Publishing that draft would create an immutable release under the wrong
        # tag, so model the detach and let the caller's post-PATCH check catch it.
        document["body"] = payload["body"]
        document["tag_name"] = payload.get("tag_name", "untagged-fixture")
        save(document)
        json.dump(payload, open(state / "body-patch.json", "w", encoding="utf-8"))
        print("{}")
        raise SystemExit(0)
    if fields.get("draft") != "false":
        fail("publish patch must send a typed boolean with -F draft=false")
    document["draft"] = False
    if "prerelease" in fields:
        document["prerelease"] = fields["prerelease"] == "true"
    document["immutable"] = os.environ.get("FAKE_IMMUTABLE_NOT_ENFORCED") != "1"
    save(document)
    print("{}")
    raise SystemExit(0)

if url == "repos/fixture/repo/releases/42" and method == "DELETE":
    (state / "deleted-release").write_text("1")
    print("{}")
    raise SystemExit(0)

if url.startswith("repos/fixture/repo/git/refs/tags/") and method == "DELETE":
    (state / "deleted-tag").write_text(url.rsplit("/", 1)[1])
    print("{}")
    raise SystemExit(0)

fail(f"unsupported API call: {method} {url}")
PY
chmod 0755 "${fake_gh}"

fake_curl="${tmp}/curl"
cat >"${fake_curl}" <<'PY'
#!/usr/bin/env python3
import json
import os
import pathlib
import shutil
import sys
import urllib.parse

state = pathlib.Path(os.environ["FAKE_GH_STATE"])
log = pathlib.Path(os.environ["FAKE_CURL_LOG"])
args = sys.argv[1:]
log.write_text(log.read_text() + " ".join(args) + "\n")
url = args[-1]
input_path = None
header = []
index = 0
while index < len(args):
    if args[index] == "--data-binary":
        value = args[index + 1]
        if not value.startswith("@"):
            raise SystemExit("upload must stream a file with --data-binary @file")
        input_path = value[1:]
        index += 2
    elif args[index] == "--header":
        header.append(args[index + 1])
        index += 2
    else:
        index += 1
if input_path is None:
    raise SystemExit("missing --data-binary")
if not url.startswith("https://uploads.github.com/repos/fixture/repo/releases/42/assets?name="):
    raise SystemExit(f"upload used the wrong host/path: {url}")
if not any(value == "Authorization: Bearer fixture-token" for value in header):
    raise SystemExit("upload did not carry the token")
if not any(value == "Content-Type: application/octet-stream" for value in header):
    raise SystemExit("upload did not set the binary content type")
name = urllib.parse.unquote(url.split("name=", 1)[1])
document = json.load(open(state / "release.json", encoding="utf-8"))
if document["draft"] is not True:
    raise SystemExit("upload attempted against a published release")
if any(asset["name"] == name for asset in document["assets"]):
    raise SystemExit("upload attempted to clobber an existing asset")
if os.environ.get("FAKE_CURL_FAIL_ONCE") == "1" and not (state / "failed-once").exists():
    (state / "failed-once").write_text("1")
    raise SystemExit(1)
next_id = max([asset["id"] for asset in document["assets"]] or [100]) + 1
shutil.copyfile(input_path, state / "files" / str(next_id))
document["assets"].append({"id": next_id, "name": name})
json.dump(document, open(state / "release.json", "w", encoding="utf-8"))
if os.environ.get("FAKE_GH_CONCURRENT_PUBLISH") == "1" and not (state / "uploaded-once").exists():
    (state / "uploaded-once").write_text("1")
    document["draft"] = False
    document["immutable"] = True
    json.dump(document, open(state / "release.json", "w", encoding="utf-8"))
print("{}")
PY
chmod 0755 "${fake_curl}"

dist="${tmp}/dist"
mkdir -p "${dist}"
manual="zerodeck-v1.2.3-linux-x86_64.tar.gz"
managed="zerodeck-v1.2.3-linux-x86_64.managed.tar.gz"
printf 'manual archive fixture\n' >"${dist}/${manual}"
printf 'managed archive fixture\n' >"${dist}/${managed}"
printf '#!/bin/sh\nexit 0\n' >"${dist}/install.sh"
install_sha="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "${dist}/install.sh")"
printf '%s  install.sh\n' "${install_sha}" >"${dist}/install.sh.sha256"
printf '[Desktop Entry]\nName=Install ZeroDeck\n' >"${dist}/ZeroDeck-Install.desktop"
printf '#!/bin/sh\nexit 0\n' >"${dist}/zerodeck-install-linux-x86_64"
write_sums() {
    python3 - "${dist}" "${manual}" "${managed}" "install.sh" "install.sh.sha256" "ZeroDeck-Install.desktop" "zerodeck-install-linux-x86_64" <<'PY'
import hashlib, sys
from pathlib import Path
dist = Path(sys.argv[1])
lines = []
for name in sys.argv[2:]:
    lines.append(f"{hashlib.sha256((dist/name).read_bytes()).hexdigest()}  {name}\n")
(dist / "SHA256SUMS.txt").write_text("".join(lines), encoding="utf-8")
PY
}

write_candidate() {
    local directory="$1" tag="$2" channel="$3"
    python3 - "${directory}" "${tag}" "${channel}" <<'PY'
import hashlib
import json
import sys
from pathlib import Path

dist, tag, channel = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
names = [
    f"zerodeck-{tag}-linux-x86_64.tar.gz",
    f"zerodeck-{tag}-linux-x86_64.managed.tar.gz",
    "install.sh",
    "install.sh.sha256",
    "ZeroDeck-Install.desktop",
    "zerodeck-install-linux-x86_64",
    "SHA256SUMS.txt",
]
assets = {}
for name in names:
    path = dist / name
    assets[name] = {
        "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        "size": path.stat().st_size,
    }
manifest = {
    "schema": 1,
    "tag": tag,
    "version": tag.removeprefix("v"),
    "channel": channel,
    "releaseId": 42,
    "sourceSha": "a" * 40,
    "releaseSha": "a" * 40,
    "buildId": f"{tag}-{'a' * 40}",
    "imageDigest": "sha256:" + "b" * 64,
    "qualificationProfile": "full" if channel == "stable" else "pr",
    "assets": assets,
}
(dist / "candidate.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
PY
}
write_sums
write_candidate "${dist}" v1.2.3 stable
export IMMUTABLE_RELEASES_CONFIRMED=1

publish() {
    bash "${repo_root}/deploy/update/publish-release.sh" \
        --repo fixture/repo --release-id 42 --tag v1.2.3 --dist "${dist}" \
        --gh "${fake_gh}" --curl "${fake_curl}" "$@"
}

draft_state() {
    python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["draft"])' \
        "${FAKE_GH_STATE}/release.json"
}

# The installer checksum must match install.sh before anything is uploaded.
cp "${dist}/install.sh.sha256" "${tmp}/install.sh.sha256.backup"
printf '%064d  install.sh\n' 0 >"${dist}/install.sh.sha256"
write_sums
if publish >"${tmp}/bad-installer-checksum.log" 2>&1; then
    echo "error: a stale install.sh.sha256 was accepted" >&2
    exit 1
fi
grep -q "install.sh.sha256 does not match install.sh" "${tmp}/bad-installer-checksum.log"
cp "${tmp}/install.sh.sha256.backup" "${dist}/install.sh.sha256"
write_sums
write_candidate "${dist}" v1.2.3 stable

# Missing managed asset: refuse before any release mutation.
mkdir -p "${tmp}/missing"
cp "${dist}/${manual}" "${tmp}/missing/"
python3 - "${tmp}/missing" "${manual}" <<'PY'
import hashlib, sys
from pathlib import Path
dist = Path(sys.argv[1])
name = sys.argv[2]
(dist / "SHA256SUMS.txt").write_text(
    f"{hashlib.sha256((dist/name).read_bytes()).hexdigest()}  {name}\n", encoding="utf-8"
)
PY
if bash "${repo_root}/deploy/update/publish-release.sh" \
    --repo fixture/repo --release-id 42 --tag v1.2.3 --dist "${tmp}/missing" \
    --gh "${fake_gh}" --curl "${fake_curl}" >"${tmp}/missing.log" 2>&1; then
    echo "error: missing managed asset was accepted" >&2
    exit 1
fi
grep -q "missing release asset" "${tmp}/missing.log" || {
    echo "error: missing asset did not fail with the expected diagnostics" >&2
    cat "${tmp}/missing.log" >&2
    exit 1
}
[[ "$(draft_state)" == "True" ]] || { echo "error: missing asset published the draft" >&2; exit 1; }

# A draft body PATCH must resend tag_name. GitHub replaces a draft's tag with an untagged-*
# placeholder when a PATCH omits it; publishing that draft then creates an immutable release under
# the wrong tag. The fake detaches the tag the same way, so this fails if the script regresses.
reset_release
write_sums
write_candidate "${dist}" v1.2.3 stable
printf 'release body fixture\nwith a second line\n' >"${tmp}/release-body.md"
if ! publish --body "${tmp}/release-body.md" >"${tmp}/body-patch.log" 2>&1; then
    echo "error: a draft body PATCH lost the tag association" >&2
    cat "${tmp}/body-patch.log" >&2
    exit 1
fi
python3 - "${FAKE_GH_STATE}" <<'PY'
import json
import sys
from pathlib import Path

state = Path(sys.argv[1])
document = json.load(open(state / "release.json", encoding="utf-8"))
patch = json.load(open(state / "body-patch.json", encoding="utf-8"))
assert document["tag_name"] == "v1.2.3", document
assert document["body"] == "release body fixture\nwith a second line\n", document["body"]
assert patch["tag_name"] == "v1.2.3", patch
PY

# The upload host and exact bytes are the release upload_url and local asset.
reset_release
write_sums
write_candidate "${dist}" v1.2.3 stable
FAKE_CURL_FAIL_ONCE=1
export FAKE_CURL_FAIL_ONCE
if publish >"${tmp}/first-upload.log" 2>&1; then
    echo "error: injected upload failure unexpectedly succeeded" >&2
    exit 1
fi
[[ "$(draft_state)" == "True" ]] || { echo "error: failed upload published the release" >&2; exit 1; }
unset FAKE_CURL_FAIL_ONCE
publish >"${tmp}/retry.log"
grep -q "https://uploads.github.com/repos/fixture/repo/releases/42/assets?name=" "${FAKE_CURL_LOG}" || {
    echo "error: upload did not use uploads.github.com upload_url" >&2
    cat "${FAKE_CURL_LOG}" >&2
    exit 1
}
grep -q "Authorization: Bearer fixture-token" "${FAKE_CURL_LOG}" || {
    echo "error: upload did not carry the token" >&2; exit 1;
}
if grep -q "releases/42/assets" "${FAKE_GH_LOG}"; then
    echo "error: asset upload went through api.github.com instead of uploads.github.com" >&2
    cat "${FAKE_GH_LOG}" >&2
    exit 1
fi
python3 - "${FAKE_GH_STATE}" "${dist}" "${manual}" "${managed}" <<'PY'
import json, sys
from pathlib import Path
state, dist = Path(sys.argv[1]), Path(sys.argv[2])
document = json.load(open(state / "release.json", encoding="utf-8"))
for name in sys.argv[3:]:
    asset = next(asset for asset in document["assets"] if asset["name"] == name)
    assert (state / "files" / str(asset["id"])).read_bytes() == (dist / name).read_bytes()
PY
publish --publish >"${tmp}/published.log"
[[ "$(draft_state)" == "False" ]] || { echo "error: --publish did not publish the release" >&2; exit 1; }
grep -q -- "-F draft=false" "${FAKE_GH_LOG}" || {
    echo "error: publish PATCH did not use a typed boolean" >&2; cat "${FAKE_GH_LOG}" >&2; exit 1;
}
if grep -q -- "-f draft=false" "${FAKE_GH_LOG}"; then
    echo "error: publish PATCH used a string boolean" >&2
    exit 1
fi
python3 - "${FAKE_GH_STATE}/release.json" <<'PY'
import json, sys
document = json.load(open(sys.argv[1]))
assert document["immutable"] is True
PY

# Published release is immutable: changed local bytes must never rewrite its assets.
published_manual="$(python3 -c 'import json,sys; print(next(a["id"] for a in json.load(open(sys.argv[1]))["assets"] if a["name"] == "zerodeck-v1.2.3-linux-x86_64.tar.gz"))' "${FAKE_GH_STATE}/release.json")"
printf 'rebuilt with different bytes\n' >"${dist}/${manual}"
write_sums
write_candidate "${dist}" v1.2.3 stable
if publish --publish >"${tmp}/immutable.log" 2>&1; then
    echo "error: published release accepted rebuilt bytes" >&2; exit 1
fi
grep -q "refusing to modify the published release" "${tmp}/immutable.log" || {
    echo "error: published-release refusal did not explain itself" >&2
    cat "${tmp}/immutable.log" >&2
    exit 1
}
python3 - "${FAKE_GH_STATE}" "${published_manual}" <<'PY'
import hashlib, sys
from pathlib import Path
state = Path(sys.argv[1])
asset_id = int(sys.argv[2])
digest = hashlib.sha256((state / "files" / str(asset_id)).read_bytes()).hexdigest()
assert digest == hashlib.sha256(b"manual archive fixture\n").hexdigest(), digest
PY

# Publishing requires the isolated policy step's confirmation. Without it, no bytes can move from
# draft to public, even when the repository does enforce immutability.
reset_release
write_sums
write_candidate "${dist}" v1.2.3 stable
unset IMMUTABLE_RELEASES_CONFIRMED
if publish --publish >"${tmp}/unconfirmed.log" 2>&1; then
    echo "error: publish proceeded without the immutable policy confirmation" >&2
    exit 1
fi
grep -q "not confirmed" "${tmp}/unconfirmed.log" || {
    echo "error: the unconfirmed policy did not explain itself" >&2
    cat "${tmp}/unconfirmed.log" >&2
    exit 1
}
export IMMUTABLE_RELEASES_CONFIRMED=1

# If the release is nevertheless mutable, it must be deleted and refused: no mutable bytes stay
# published just because the policy step succeeded.
reset_release
write_sums
write_candidate "${dist}" v1.2.3 stable
FAKE_IMMUTABLE_NOT_ENFORCED=1
export FAKE_IMMUTABLE_NOT_ENFORCED
if publish --publish >"${tmp}/mutable-published.log" 2>&1; then
    echo "error: a mutable published release was accepted" >&2
    exit 1
fi
grep -q "deleting release 42" "${tmp}/mutable-published.log" || {
    echo "error: the mutable release was not deleted" >&2
    cat "${tmp}/mutable-published.log" >&2
    exit 1
}
grep -q "keeping tag v1.2.3" "${tmp}/mutable-published.log" || {
    echo "error: the mutable release did not keep its version reservation" >&2
    cat "${tmp}/mutable-published.log" >&2
    exit 1
}
[[ -f "${FAKE_GH_STATE}/deleted-release" ]] || {
    echo "error: the mutable release deletion was not requested" >&2
    exit 1
}
[[ ! -f "${FAKE_GH_STATE}/deleted-tag" ]] || {
    echo "error: the mutable release deleted its tag instead of keeping the reservation" >&2
    exit 1
}
unset FAKE_IMMUTABLE_NOT_ENFORCED

# A concurrent human publish invalidates the draft before the next mutation; fail loudly.
reset_release
write_sums
write_candidate "${dist}" v1.2.3 stable
FAKE_GH_CONCURRENT_PUBLISH=1
export FAKE_GH_CONCURRENT_PUBLISH
if publish --publish >"${tmp}/concurrent.log" 2>&1; then
    echo "error: concurrent publication was not detected" >&2
    exit 1
fi
grep -q "no longer a draft" "${tmp}/concurrent.log" || {
    echo "error: concurrent publication did not fail with a draft-race diagnostic" >&2
    cat "${tmp}/concurrent.log" >&2
    exit 1
}
unset FAKE_GH_CONCURRENT_PUBLISH

# Without --gh/--curl the tools are resolved through PATH (the way the workflows call the script).
reset_release
write_sums
write_candidate "${dist}" v1.2.3 stable
path_bin="${tmp}/path-bin"
mkdir -p "${path_bin}"
cp "${fake_gh}" "${path_bin}/gh"
cp "${fake_curl}" "${path_bin}/curl"
PATH="${path_bin}:${PATH}" bash "${repo_root}/deploy/update/publish-release.sh" \
    --repo fixture/repo --release-id 42 --tag v1.2.3 --dist "${dist}" >"${tmp}/path.log" 2>&1 || {
    echo "error: publish-release.sh could not resolve gh/curl through PATH" >&2
    cat "${tmp}/path.log" >&2
    exit 1
}

# A prerelease publishes only as a prerelease: Stable must not be able to opt into that flag, and a
# `-beta.N` tag must not publish without it and become eligible for `latest`.
if publish --publish --prerelease >"${tmp}/stable-prerelease.log" 2>&1; then
    echo "error: a Stable tag was published with --prerelease" >&2
    exit 1
fi
grep -q "Stable release; --prerelease is only for -beta tags" "${tmp}/stable-prerelease.log"

beta_tag="v1.2.3-beta.1"
beta_dist="${tmp}/beta-dist"
mkdir -p "${beta_dist}"
for asset in install.sh install.sh.sha256 ZeroDeck-Install.desktop zerodeck-install-linux-x86_64; do
    cp "${dist}/${asset}" "${beta_dist}/${asset}"
done
printf 'beta manual archive fixture\n' \
    >"${beta_dist}/zerodeck-${beta_tag}-linux-x86_64.tar.gz"
printf 'beta managed archive fixture\n' \
    >"${beta_dist}/zerodeck-${beta_tag}-linux-x86_64.managed.tar.gz"
python3 - "${beta_dist}" "${beta_tag}" <<'PY'
import hashlib, sys
from pathlib import Path
dist, tag = Path(sys.argv[1]), sys.argv[2]
names = [
    f"zerodeck-{tag}-linux-x86_64.tar.gz",
    f"zerodeck-{tag}-linux-x86_64.managed.tar.gz",
    "install.sh",
    "install.sh.sha256",
    "ZeroDeck-Install.desktop",
    "zerodeck-install-linux-x86_64",
]
(dist / "SHA256SUMS.txt").write_text(
    "".join(f"{hashlib.sha256((dist / name).read_bytes()).hexdigest()}  {name}\n" for name in names),
    encoding="utf-8",
)
PY
write_candidate "${beta_dist}" "${beta_tag}" beta
publish_beta() {
    bash "${repo_root}/deploy/update/publish-release.sh" \
        --repo fixture/repo --release-id 42 --tag "${beta_tag}" --dist "${beta_dist}" \
        --gh "${fake_gh}" --curl "${fake_curl}" "$@"
}
FAKE_RELEASE_TAG="${beta_tag}"
export FAKE_RELEASE_TAG
reset_release
if publish_beta --publish >"${tmp}/beta-as-stable.log" 2>&1; then
    echo "error: a prerelease was published without --prerelease" >&2
    exit 1
fi
grep -q "pass --prerelease" "${tmp}/beta-as-stable.log"
publish_beta --publish --prerelease >"${tmp}/beta-published.log" 2>&1
grep -q -- "-F prerelease=true" "${FAKE_GH_LOG}" || {
    echo "error: prerelease publish did not send -F prerelease=true" >&2
    cat "${FAKE_GH_LOG}" >&2
    exit 1
}
python3 - "${FAKE_GH_STATE}/release.json" <<'PY'
import json, sys
document = json.load(open(sys.argv[1]))
assert document["draft"] is False, document
assert document["prerelease"] is True, document
PY
unset FAKE_RELEASE_TAG

echo "publish tests passed"
