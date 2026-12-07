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
if [[ "${version}" != *-* ]]; then
    latest="$(gh api "repos/${repo}/releases/latest" --jq .tag_name)"
    if [[ "${latest}" == "${tag}" ]]; then
        series="${version#v}"
        tags+=(--tag "${image}:${series%.*}" --tag "${image}:latest")
    fi
else
    # A prerelease only ever moves the opt-in beta alias; Stable tags and `latest` stay untouched.
    tags+=(--tag "${image}:beta")
fi
docker buildx imagetools create --prefer-index=false "${tags[@]}" "${image}@${digest}"
