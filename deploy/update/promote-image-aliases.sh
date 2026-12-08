#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 4 || ! "$1" =~ ^[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$ || \
      ! "$2" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ || \
      ! "$3" =~ ^sha256:[a-f0-9]{64}$ || ! "$4" =~ ^[0-9]+\.[0-9]+\.[0-9]+([_-][0-9A-Za-z_.-]+)?$ ]]; then
    echo "usage: promote-image-aliases.sh <owner/repo> <release tag> <sha256:digest> <image version>" >&2
    exit 2
fi

repo="$1"
tag="$2"
digest="$3"
image="ghcr.io/$(printf '%s' "${repo}" | tr '[:upper:]' '[:lower:]')"
tags=(--tag "${image}:$4")
version="${tag%%+*}"
releases="$(gh api "repos/${repo}/releases?per_page=100")"
if [[ "${version}" != *-* ]]; then
    latest="$(python3 - "${releases}" <<'PY'
import json
import re
import sys

pattern = re.compile(r"^v(\d+)\.(\d+)\.(\d+)(?:\+[0-9A-Za-z.-]+)?$")
best = None
for release in json.loads(sys.argv[1]):
    if release.get("draft") or release.get("prerelease"):
        continue
    match = pattern.fullmatch(release.get("tag_name", ""))
    if not match:
        continue
    key = tuple(int(part) for part in match.groups())
    if best is None or key > best[0]:
        best = (key, release["tag_name"])
print(best[1] if best else "")
PY
)"
    if [[ "${latest}" == "${tag}" ]]; then
        series="${version#v}"
        tags+=(--tag "${image}:${series%.*}" --tag "${image}:latest")
    fi
else
    # A prerelease only moves the opt-in beta alias, and only when it is the newest published
    # prerelease. A re-run of an older beta can never roll the alias backwards.
    latest="$(python3 - "${releases}" <<'PY'
import json
import re
import sys

pattern = re.compile(r"^v(\d+)\.(\d+)\.(\d+)-([0-9A-Za-z.-]+)$")
best = None
for release in json.loads(sys.argv[1]):
    if release.get("draft") or not release.get("prerelease"):
        continue
    match = pattern.fullmatch(release.get("tag_name", ""))
    if not match:
        continue
    pre = []
    for part in match.group(4).split("."):
        pre.append((0, int(part)) if part.isdigit() else (1, part))
    key = (int(match.group(1)), int(match.group(2)), int(match.group(3)), tuple(pre))
    if best is None or key > best[0]:
        best = (key, release["tag_name"])
print(best[1] if best else "")
PY
)"
    if [[ "${latest}" != "${tag}" ]]; then
        echo "promote-image-aliases: ${tag} is not the newest published beta (${latest:-none}); leaving beta unchanged" >&2
        docker buildx imagetools create --prefer-index=false "${tags[@]}" "${image}@${digest}"
        exit 0
    fi
    tags+=(--tag "${image}:beta")
fi
docker buildx imagetools create --prefer-index=false "${tags[@]}" "${image}@${digest}"
